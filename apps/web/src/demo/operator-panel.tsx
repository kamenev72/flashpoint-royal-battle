import {useEffect,useLayoutEffect,useRef,useState} from 'react';
import {Dialog} from 'radix-ui';
import {address} from '@solana/kit';
import {DemoLifecycleIntentSchema,U64_MAX,demoLifecycleRequiredWallets,validateDemoLifecycleAction,validateJournalRecord,verifyNativeTerms,type DemoCatalog,type ImmutableTerms,type JournalRecord} from '@flashpoint/client';
import {MoneyValue} from '../components/money-value';
import {OperationList} from '../operations/operation-list';
import type {DemoLifecycleController,DemoLifecycleReview,DemoLifecycleState,DemoLifecycleTracking} from './lifecycle-controller';

export type DemoOperatorPanelProps=Readonly<{controller:DemoLifecycleController;canOperate:boolean;contextKey:string|number;unavailableReason?:string}>;
type Run=NonNullable<DemoLifecycleState['run']>;
type Action=DemoLifecycleReview['intent']['action']['kind'];
const actionLabels:Record<Action,string>={create_then_pause:'Создать рынок и приостановить',pause:'Приостановить приём',fence:'Закрыть прежнюю эпоху и приостановить',extend_then_resume:'Продлить допуск и возобновить приём',resume:'Возобновить приём',resolve:'Зафиксировать исход',void:'Аннулировать рынок'};
const roleLabels:Record<Action,string>={create_then_pause:'Создатель и паузер',pause:'Паузер',fence:'Паузер',extend_then_resume:'Паузер',resume:'Паузер',resolve:'Резолвер',void:'Резолвер'};
const voidLabels={none:'нет причины',winner_no_shares:'у победившего исхода нет долей',false_premise:'ложная предпосылка',episode_cancelled:'эпизод отменён',unresolvable:'исход не разрешим'};
function uint(value:unknown):value is string{return typeof value==='string'&&/^(0|[1-9][0-9]{0,19})$/.test(value)&&BigInt(value)<=U64_MAX;}
function runId(value:string){return uint(value)&&value!=='0';}
function requestId(value:string){return /^[A-Za-z0-9_-]{1,80}$/.test(value);}
function digest(value:string){return /^[a-f0-9]{64}$/.test(value);}
function sol(value:unknown):value is bigint{return typeof value==='bigint'&&value>=0n&&value<=U64_MAX;}
function shownSol(value:unknown){return sol(value)?value:null;}
function actionLabel(kind:Action){return actionLabels[kind]??'Неизвестное действие';}
function failure(error:unknown){
 const detail=error instanceof Error?error.message:'Ответ недоступен';
 return detail==='Lifecycle review unavailable'?'Действие недоступно. Проверьте роль, сессию, исходный прогон и срок подготовки.':`Не удалось завершить действие: ${detail}`;
}
/** UI completeness is only a refusal boundary. The controller owns fresh auth,
 * source, native height, mandatory debits and the final signing/send fences. */
function complete(review:DemoLifecycleReview,run:Run|null,intentId:string,price:string):boolean{
 try{
  const parsed=DemoLifecycleIntentSchema.safeParse(review.intent);if(!parsed.success||!run)return false;
  validateDemoLifecycleAction(parsed.data);
  const original=run.intents.find(intent=>intent.intent_id===intentId),profile=review.profile;
  if(!original||JSON.stringify(original)!==JSON.stringify(review.intent)||run.label!=='reconstruction'||review.label!=='reconstruction'||review.canSign!==true
   ||!runId(review.runId)||review.runId!==run.run_id||review.expectedCursor!==run.cursor||review.sourceDigest!==run.source_digest||review.profileDigest!==run.profile_digest
   ||review.genesis!==run.genesis||review.program!==run.program||review.wallet!==run.operator_wallet||review.wallet!==profile.roles.admin
   ||review.genesis!==profile.expectedGenesisHash||review.program!==profile.programAddress||review.endpoint!==profile.rpcUrl
   ||!digest(review.preparationId)||!digest(review.fingerprint)||!digest(review.sourceDigest)||!digest(review.profileDigest)
   ||!uint(review.expectedCursor)||!uint(review.admittedContextSlot)||!uint(review.blockhashContextSlot)||!uint(review.lastValidBlockHeight)
   ||!uint(review.computeUnitPriceMicroLamports)||review.computeUnitPriceMicroLamports!==price
   ||!Number.isInteger(review.computeUnitLimit)||review.computeUnitLimit<1||review.computeUnitLimit>4294967295)return false;
  for(const key of [review.wallet,review.genesis,review.program,review.blockhash,profile.mintAddress,...Object.values(profile.roles)])address(key);
  const required=demoLifecycleRequiredWallets(parsed.data,review.wallet,profile.roles);
  if(required.some(wallet=>wallet!==review.wallet)||[...review.intent.required_wallets].sort().join(',')!==required.join(','))return false;
  return sol(review.solFee)&&sol(review.rent)&&sol(review.solTotal)&&sol(review.payerLamports)&&review.solFee+review.rent===review.solTotal&&review.payerLamports>=review.solTotal;
 }catch{return false;}
}
function IntentDetails({review,terms}:{review:DemoLifecycleReview;terms:ImmutableTerms}){
 const intent=review.intent,original=intent.original_terms,expected=intent.expected,action=intent.action;
 const role=roleLabels[action.kind]??'Роль неизвестна';
 const authorities=action.kind==='create_then_pause'?[review.profile.roles.creatorAuthority,review.profile.roles.pauserAuthority]:[action.kind==='resolve'||action.kind==='void'?review.profile.roles.resolverAuthority:review.profile.roles.pauserAuthority];
 return <>
  <p>{actionLabel(action.kind)}</p><p>{terms.question}</p><p>{terms.period}. {terms.rules}</p>
  {action.kind==='resolve'&&<p>Исход: {terms.outcomes.find(outcome=>outcome.index===action.index)?.label??'неизвестен'}</p>}
  {action.kind==='void'&&<p>Причина: {voidLabels[action.reason]}</p>}
  <dl className="market-provenance">
   <dt>Роль действия</dt><dd>{role}</dd><dt>Адреса роли</dt><dd>{[...new Set(authorities)].join(', ')}</dd>
   <dt>Оператор (admin)</dt><dd>{review.profile.roles.admin}</dd>
   <dt>Исходный рынок</dt><dd aria-label="Исходный рынок">{intent.market_id}</dd>
   <dt>Источник</dt><dd aria-label="Источник">{original.source_id}</dd><dt>Fixture</dt><dd aria-label="Fixture">{original.fixture_id}</dd>
   <dt>Шаблон</dt><dd aria-label="Шаблон">{original.template_id}, версия {original.template_version}</dd>
   <dt>Версии правил и локальной финальности</dt><dd>{original.rule_version} / {original.local_finality_policy_version}</dd>
   <dt>Исходный счёт</dt><dd>{original.observed_birth_score.join(':')}</dd>
   <dt>Исходное открытие</dt><dd>seq {original.opening_seq}; модель {original.opening_clock_ms} ms; действие {original.original_action_id}</dd>
   <dt>Порядок исходов</dt><dd>{terms.outcomes.map(outcome=>`${outcome.index}: ${outcome.label}`).join(', ')}; k={original.k}</dd>
   <dt>Исходный курсор события</dt><dd>{intent.basis.seq}</dd><dt>Ожидаемый курсор прогона</dt><dd>{review.expectedCursor}</dd>
   <dt>Ожидаемая Config seq</dt><dd>{intent.admission_config_seq}</dd>
   <dt>Ожидаемая эпоха</dt><dd aria-label="Ожидаемая эпоха">{expected?.epoch??'рынок ещё не создан'}</dd>
   <dt>Ожидаемые счётчики lifecycle / event</dt><dd>{expected?`${expected.lifecycle_seq} / ${expected.event_seq}`:'рынок ещё не создан'}</dd>
   <dt>Ожидаемое состояние рынка</dt><dd>{expected?.status??'рынок ещё не создан'}</dd>
   <dt>Исходный срок допуска (слот)</dt><dd>{expected?.admission_deadline_slot??'рынок ещё не создан'}</dd>
   {'admission_deadline_slot' in action&&<><dt>Слот допуска действия</dt><dd>{action.admission_deadline_slot}</dd></>}
  </dl>
  <details><summary>Исходные идентификаторы и условия</summary><dl className="market-provenance">
   <dt>Intent</dt><dd>{intent.intent_id}</dd><dt>Ключ вопроса</dt><dd>{intent.question_key}</dd><dt>Хеш условий</dt><dd>{intent.terms_hash}</dd>
   <dt>Birth ref</dt><dd>{original.birth_ref}</dd><dt>Канонические условия</dt><dd>{original.canonical_hex}</dd>
   {'resolution_ref' in action&&<><dt>Ссылка исхода</dt><dd>{action.resolution_ref}</dd></>}
   <dt>Источник реконструкции</dt><dd>{review.sourceDigest}</dd><dt>Профиль</dt><dd>{review.profileDigest}</dd><dt>Подготовка</dt><dd>{review.preparationId}</dd>
  </dl></details>
 </>;
}
type Captured=Readonly<{review:DemoLifecycleReview;terms:ImmutableTerms;generation:number;read:DemoLifecycleController['read'];submit:DemoLifecycleController['submit']}>;

export function DemoOperatorPanel({controller,canOperate,contextKey,unavailableReason}:DemoOperatorPanelProps){
 const [catalog,setCatalog]=useState<DemoCatalog|null>(null),[match,setMatch]=useState(''),[number,setNumber]=useState(''),[startRequest,setStartRequest]=useState(''),[advanceRequest,setAdvanceRequest]=useState(''),[through,setThrough]=useState(''),[consent,setConsent]=useState(false),[price,setPrice]=useState('0'),[intentId,setIntentId]=useState('');
 const [run,setRun]=useState<Run|null>(null),[review,setReview]=useState<Captured|null>(null),[open,setOpen]=useState(false),[busy,setBusy]=useState(false),[error,setError]=useState<string|null>(null),[records,setRecords]=useState<readonly JournalRecord[]>([]),[observations,setObservations]=useState<Readonly<Record<string,DemoLifecycleTracking>>>({});
 const generation=useRef(0),epoch=useRef(0),listVersion=useRef(0),alive=useRef(false),pending=useRef<object|null>(null),captured=useRef<Captured|null>(null);
 const scope=useRef({controller,canOperate,contextKey});
 const current=(token:number)=>alive.current&&generation.current===token&&scope.current.controller===controller&&scope.current.contextKey===contextKey&&scope.current.canOperate===canOperate;
 function clearReview(clearRun=false){
  generation.current++;controller.invalidate();captured.current=null;pending.current=null;setReview(null);setOpen(false);setBusy(false);setError(null);
  if(clearRun){setRun(null);setIntentId('');}
 }
 async function journal(scopeEpoch:number){
  const version=++listVersion.current,rows=(await controller.list()).map(validateJournalRecord);
  if(alive.current&&epoch.current===scopeEpoch&&scope.current.controller===controller&&listVersion.current===version)setRecords(rows);
 }
 useLayoutEffect(()=>{
  alive.current=true;scope.current={controller,canOperate,contextKey};epoch.current++;generation.current++;controller.invalidate();captured.current=null;pending.current=null;
  setReview(null);setOpen(false);setBusy(false);setError(null);setRun(null);setIntentId('');setConsent(false);setObservations({});setRecords([]);setCatalog(null);
  return ()=>{alive.current=false;epoch.current++;generation.current++;pending.current=null;captured.current=null;controller.invalidate();};
 },[controller,contextKey,canOperate]);
 useEffect(()=>{
  const token=epoch.current;
  void controller.catalog().then(value=>{if(alive.current&&epoch.current===token){setCatalog(value);setMatch(previous=>value.items.some(item=>item.match_id===previous)?previous:value.items[0]?.match_id??'');}}).catch(cause=>{if(alive.current&&epoch.current===token)setError(failure(cause));});
  void journal(token).catch(cause=>{if(alive.current&&epoch.current===token)setError(`Журнал недоступен. ${failure(cause)}`);});
 },[controller,contextKey,canOperate]);
 async function perform(mutates:boolean,action:(token:number)=>Promise<void>){
  if(!alive.current||pending.current||mutates&&!scope.current.canOperate)return;
  const token=generation.current,marker={};pending.current=marker;setBusy(true);setError(null);
  try{await action(token);}catch(cause){if(current(token))setError(failure(cause));}
  finally{if(pending.current===marker){pending.current=null;if(current(token))setBusy(false);}}
 }
 const selection=catalog?.items.find(item=>item.match_id===match)??null;
 function acceptRun(token:number){
  if(!current(token))return;const next=controller.read().run;
  if(!selection||!next||next.label!=='reconstruction'||next.run_id!==number||next.match_id!==selection.match_id||next.source_digest!==selection.source_digest)throw Error('Исходный прогон не совпадает с выбранной реконструкцией');
  setRun(next);setIntentId(next.intents[0]?.intent_id??'');
 }
 function selectRun(start:boolean){
  if(!selection||!runId(number)||start&&(!consent||!requestId(startRequest)||!canOperate)||pending.current)return;
  clearReview(true);
  void perform(start,async token=>{
   const selected={run_id:number,match_id:selection.match_id,source_digest:selection.source_digest};
   if(start)await controller.startRun({...selected,request_id:startRequest,expected_cursor:'0',consent_version:1});else await controller.readRun(selected);
   acceptRun(token);
  });
 }
 function advance(){
  if(!run||!canOperate||!consent||!uint(through)||BigInt(through)<BigInt(run.cursor)||!requestId(advanceRequest)||pending.current)return;
  clearReview();void perform(true,async token=>{await controller.advanceRun({request_id:advanceRequest,expected_cursor:run.cursor,through_seq:through,consent_version:1});acceptRun(token);});
 }
 const original=run?.intents.find(intent=>intent.intent_id===intentId)??null;
 const unresolved=run!==null&&records.some(record=>record.lifecycleBinding!==undefined&&record.lifecycleBinding.runId===run.run_id&&record.lifecycleBinding.intentId===intentId&&!['finalized','failed'].includes(record.state));
 async function prepare(){
  if(!canOperate||!consent||!original||!uint(price)||unresolved||pending.current)return;
  clearReview();const read=controller.read,submit=controller.submit;
  await perform(true,async token=>{
   const value=await controller.prepare({intentId,computeUnitPriceMicroLamports:price});
   if(!current(token)||controller.read!==read||controller.submit!==submit||read().review!==value)return;
   // The schema's data copy is used only for canonical text. Keep the exact
   // controller review object for display admission and submission.
   const original=DemoLifecycleIntentSchema.parse(value.intent);
   const terms=await verifyNativeTerms({market_id:original.market_id,question_key:original.question_key,terms_hash:original.terms_hash,original_terms:original.original_terms},{mode:'direct'});
   if(!current(token)||controller.read!==read||controller.submit!==submit||read().review!==value)return;
   const snapshot={review:value,terms,generation:token,read,submit};captured.current=snapshot;setReview(snapshot);
  });
 }
 const ready=review!==null&&canOperate&&consent&&review.generation===generation.current&&review.read===controller.read&&review.submit===controller.submit&&controller.read().review===review.review&&complete(review.review,run,intentId,price);
 async function sign(){
  const saved=captured.current;
  if(!saved||pending.current||!canOperate||!consent||saved.generation!==generation.current||saved.read!==controller.read||saved.submit!==controller.submit||saved.read().review!==saved.review||!complete(saved.review,run,intentId,price))return;
  const scopeEpoch=epoch.current;
  await perform(true,async token=>{
   try{await saved.submit(saved.review);}
   finally{if(current(token)){captured.current=null;setReview(null);setOpen(false);await journal(scopeEpoch);}}
  });
 }
 async function track(id:string){
  const scopeEpoch=epoch.current;
  await perform(false,async token=>{const observed=await controller.track(id);if(!current(token))return;setObservations(previous=>({...previous,[id]:observed}));await journal(scopeEpoch);});
 }
 function resend(id:string){
  const record=records.find(row=>row.id===id);
  if(!canOperate||pending.current||!record?.lifecycleBinding||record.packet===null||!['signed','UNKNOWN'].includes(record.state))return;
  clearReview();const scopeEpoch=epoch.current;
  void perform(true,async token=>{try{await controller.resend(id);}finally{if(current(token))await journal(scopeEpoch);}});
 }
 return <section className="market-view demo-operator-panel" aria-label="Оператор реконструкции">
  <header className="match-header"><h2>Оператор реконструкции</h2><p>Публичный порядок событий; время реконструкции — модель. Это не live-трансляция.</p><p>Готовность интерфейса не даёт права подписи: контроллер повторно проверяет сессию, роли и данные.</p></header>
  <div className="market-body"><div className="market-context">
   <label>Матч реконструкции<select value={match} onChange={event=>{clearReview(true);setConsent(false);setMatch(event.target.value);}}>{catalog?.items.map(item=><option key={item.match_id} value={item.match_id}>{item.label} · {item.date}</option>)}</select></label>
   {selection&&<p>Источник {selection.source_id}; {selection.evidence_class}; timing: {selection.timing}.</p>}
   <label>Номер прогона<input inputMode="numeric" value={number} onChange={event=>{clearReview(true);setNumber(event.target.value);}}/></label>
   <button type="button" disabled={busy||!selection||!runId(number)} onClick={()=>selectRun(false)}>Прочитать прогон</button>
   <label><input type="checkbox" checked={consent} onChange={event=>{clearReview();setConsent(event.target.checked);}}/>Я понимаю, что это реконструкция с модельным временем</label>
   <label>ID запроса запуска<input value={startRequest} onChange={event=>{clearReview();setStartRequest(event.target.value);}}/></label>
   <button type="button" disabled={busy||!canOperate||!consent||!selection||!runId(number)||!requestId(startRequest)} onClick={()=>selectRun(true)}>Начать реконструкцию</button>
   {run&&<><p>Курсор реконструкции: {run.cursor}</p><p>Исходное начало модели: {run.start_ms} ms; fixture {run.fixture_id}.</p>
    <label>Продвинуть до seq<input inputMode="numeric" value={through} onChange={event=>{clearReview();setThrough(event.target.value);}}/></label>
    <label>ID запроса продвижения<input value={advanceRequest} onChange={event=>{clearReview();setAdvanceRequest(event.target.value);}}/></label>
    <button type="button" disabled={busy||!canOperate||!consent||!uint(through)||BigInt(through)<BigInt(run.cursor)||!requestId(advanceRequest)} onClick={advance}>Продвинуть реконструкцию</button>
   </>}
  </div><div className="purchase-slot">
   <label>Исходное действие<select value={intentId} onChange={event=>{clearReview();setIntentId(event.target.value);}}><option value="">Выберите действие</option>{run?.intents.map(intent=><option key={intent.intent_id} value={intent.intent_id}>{actionLabel(intent.action.kind)} · {intent.market_id}</option>)}</select></label>
   <label>Цена CU, micro-lamports<input inputMode="numeric" value={price} onChange={event=>{clearReview();setPrice(event.target.value);}}/></label>
   <button type="button" disabled={busy||!canOperate||!consent||!original||!uint(price)||unresolved} onClick={()=>void prepare()}>Подготовить исходное действие</button>
   {unresolved&&<p role="status">Исходная операция уже сохранена. Проверьте её статус; UNKNOWN не получает новую подпись или срок жизни.</p>}
   {!canOperate&&<p role="status">{unavailableReason??'Войдите с разрешённым операторским кошельком. Публичное чтение и проверка статуса доступны.'}</p>}
   {busy&&<p role="status">Проверяется исходное действие…</p>}{error&&<p className="data-state data-state--error" role="alert">{error}</p>}
   {review&&<Dialog.Root open={open} onOpenChange={setOpen}><Dialog.Trigger asChild><button type="button">Проверить действие</button></Dialog.Trigger><Dialog.Portal><Dialog.Overlay className="review-overlay"/><Dialog.Content className="review-dialog"><Dialog.Title>Проверка исходного действия</Dialog.Title><Dialog.Description>Сверьте действие, неизменные условия, кошелёк и точные расходы перед подписью.</Dialog.Description>
    <IntentDetails review={review.review} terms={review.terms}/><p>Время реконструкции — модель; подпись и финальность сети наблюдаются отдельно.</p>
    <dl className="market-provenance"><dt>Прогон</dt><dd>{review.review.runId}</dd><dt>Кошелёк</dt><dd>{review.review.wallet}</dd>
     <dt>Сеть</dt><dd>{review.review.mode==='devnet'?'Devnet':'Локальная репетиция'}: {review.review.endpoint}</dd><dt>Genesis</dt><dd>{review.review.genesis}</dd><dt>Программа</dt><dd>{review.review.program}</dd>
     <dt>Тестовый актив tUSDC</dt><dd>{review.review.profile.mintAddress}; classic SPL, 6 знаков</dd>
     <dt>Комиссия сети</dt><dd><MoneyValue label="Комиссия сети" amount={shownSol(review.review.solFee)} unit="SOL"/></dd>
     <dt>Rent</dt><dd><MoneyValue label="Rent" amount={shownSol(review.review.rent)} unit="SOL"/></dd>
     <dt>Всего SOL</dt><dd><MoneyValue label="Всего SOL" amount={shownSol(review.review.solTotal)} unit="SOL"/></dd>
     <dt>Баланс плательщика</dt><dd><MoneyValue label="Баланс плательщика" amount={shownSol(review.review.payerLamports)} unit="SOL"/></dd>
     <dt>Последняя допустимая высота блока</dt><dd aria-label="Последняя допустимая высота блока">{review.review.lastValidBlockHeight}</dd>
     <dt>Слот контекста допуска / blockhash</dt><dd>{review.review.admittedContextSlot} / {review.review.blockhashContextSlot}</dd>
     <dt>Цена CU</dt><dd aria-label="Цена CU">{review.review.computeUnitPriceMicroLamports} micro-lamports</dd><dt>Лимит CU</dt><dd aria-label="Лимит CU">{review.review.computeUnitLimit}</dd>
    </dl><p>Слот контекста не является слотом исполнения.</p>
    {!ready&&<p role="alert">Проверка устарела, роль не совпадает или обязательные поля недоступны. Подпись заблокирована.</p>}
    <button type="button" disabled={!ready||busy} onClick={()=>void sign()}>Подписать действие</button><Dialog.Close asChild><button type="button" disabled={busy}>Закрыть</button></Dialog.Close>
   </Dialog.Content></Dialog.Portal></Dialog.Root>}
  </div></div>
  <div className="market-context"><OperationList records={records} onTrack={track}/>
   {records.filter(record=>record.lifecycleBinding&&record.packet!==null&&['signed','UNKNOWN'].includes(record.state)).map(record=><div key={record.id}><p>Повторная отправка использует только сохранённые байты и исходную высоту срока жизни. Контроллер проверяет допустимость отправки; новая подпись не создаётся.</p><button type="button" disabled={busy||!canOperate} onClick={()=>resend(record.id)}>Повторить отправку сохранённых байтов {record.id}</button></div>)}
   {Object.entries(observations).map(([id,observation])=><section key={id} aria-label={`Наблюдение реконструкции ${id}`}><h3>Наблюдение реконструкции {id}</h3>
    {observation.native?<><p>Состояние транспорта backend: {observation.native.transport}</p><p>Постусловия аккаунтов: {observation.native.accounts_satisfied?'наблюдались':'не наблюдались'}</p><p>Попытка отправки: {observation.native.attempted?'зафиксирована':'не зафиксирована'}</p><p>Контекст наблюдения: слот {observation.native.observation_context_slot}; это не слот исполнения.</p><p>Допустимость сохранённого источника: {observation.native.persisted_source_eligible?'наблюдалась':'не подтверждена'}</p></>:<p>Наблюдение backend недоступно; состояние журнала сохранено.</p>}
    <p>HTTP-ответ, попытка отправки и постусловия аккаунтов не доказывают принятие RPC или финальный результат. Статус исходной подписи показан в журнале отдельно.</p>
   </section>)}
  </div>
 </section>;
}
