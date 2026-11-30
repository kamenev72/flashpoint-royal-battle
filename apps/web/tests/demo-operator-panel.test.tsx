import React from 'react';
import {webcrypto} from 'node:crypto';
import {afterEach,beforeEach,describe,expect,it,vi} from 'vitest';
import {act,cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {address,getBase58Decoder,getTransactionEncoder,type Transaction} from '@solana/kit';
import {commitJournalSigned,hashBytes,reserveJournal,transitionJournal,type DemoCatalog,type DemoLifecycleIntent,type DemoLifecycleStatus,type DemoRunState,type JournalRecord,type LifecyclePacketBinding,type SignedPacket} from '@flashpoint/client';
import corpus from '../../../clients/ts/tests/fixtures/fp005-lifecycle-messages.json';
import {operationFixture} from './fixtures/operations';
import {DemoOperatorPanel} from '../src/demo/operator-panel';
import type {DemoLifecycleController,DemoLifecycleReview} from '../src/demo/lifecycle-controller';

// Public native-built corpus and boundary stubs only: no bank admission, wallet
// credentials, valid cryptographic signature, RPC send or runtime authority.
beforeEach(()=>vi.stubGlobal('crypto',webcrypto));
afterEach(()=>{cleanup();vi.restoreAllMocks();vi.unstubAllGlobals();});
function deferred<T>(){let resolve!:(value:T)=>void;const promise=new Promise<T>(yes=>resolve=yes);return {promise,resolve};}
function fixture(kind='create_then_pause'){
 const vector=corpus.vectors.find(row=>row.id===kind+'-cu-price-0')!;
 const native=vector.nativePreparation,profile=vector.expectedLifecycleProfile;
 const intent=structuredClone(vector.originalIntent) as DemoLifecycleIntent;
 const run:DemoRunState={schema_version:1,label:'reconstruction',match_id:'eng-arg-2026',run_id:'1',fixture_id:'91',source_digest:native.source_digest,profile_digest:native.profile_digest,genesis:native.genesis,program:native.program,operator_wallet:native.operator_wallet,consent_version:1,start_ms:'1700000000000',cursor:'4',context_slot:'101',config_seq:'1',projection_digest:intent.basis.projection_digest,intents:[intent]};
 const review:DemoLifecycleReview={id:'lifecycle_'+native.preparation_id,scope:'lifecycle_scope',fingerprint:'a'.repeat(64),label:'reconstruction',intent,runId:'1',preparationId:native.preparation_id,mode:'local-rehearsal',endpoint:native.endpoint,profile:profile as DemoLifecycleReview['profile'],profileDigest:native.profile_digest,sourceDigest:native.source_digest,expectedCursor:'4',wallet:native.operator_wallet,genesis:native.genesis,program:native.program,admittedContextSlot:native.admitted_context_slot,blockhashContextSlot:native.blockhash_context_slot,blockhash:native.blockhash,lastValidBlockHeight:native.last_valid_block_height,computeUnitPriceMicroLamports:'0',computeUnitLimit:native.compute_unit_limit,solFee:5000n,rent:60000n,solTotal:65000n,payerLamports:10000000n,canSign:true};
 const catalog:DemoCatalog={schema_version:1,items:[{match_id:run.match_id,date:'2026-07-15',source_id:7,source_digest:run.source_digest,label:'England vs Argentina',evidence_class:'tracking-only',timing:'model'},{match_id:'second-2026',date:'2026-08-01',source_id:7,source_digest:'c'.repeat(64),label:'Другой публичный матч',evidence_class:'tracking-only',timing:'model'}]};
 let loaded:DemoRunState|null=null,current:DemoLifecycleReview|null=null,rows:readonly JournalRecord[]=[];
 const methods={read:vi.fn(()=>({label:'reconstruction' as const,run:loaded,review:current})),invalidate:vi.fn(()=>{current=null;}),catalog:vi.fn(async()=>catalog),readRun:vi.fn<DemoLifecycleController['readRun']>(async()=>{loaded=run;return run;}),startRun:vi.fn<DemoLifecycleController['startRun']>(async()=>{loaded=run;return run;}),advanceRun:vi.fn<DemoLifecycleController['advanceRun']>(async()=>{loaded=run;return run;}),prepare:vi.fn<DemoLifecycleController['prepare']>(async()=>{current=review;return review;}),submit:vi.fn<DemoLifecycleController['submit']>(async()=>{current=null;const record=operationFixture('reserved',true);rows=[record];return record;}),list:vi.fn(async()=>rows),track:vi.fn<DemoLifecycleController['track']>(async()=>({record:rows[0]!,native:null,nativeUnavailable:true})),resend:vi.fn<DemoLifecycleController['resend']>(async()=>rows[0]!)};
 return {controller:methods as DemoLifecycleController,methods,run,review,intent,native,catalog,setCurrent:(value:DemoLifecycleReview|null)=>{current=value;},setRows:(value:readonly JournalRecord[])=>{rows=value;}};
}
async function catalogue(){await screen.findByRole('option',{name:/England vs Argentina/});}
async function read(){await catalogue();fireEvent.change(screen.getByLabelText('Номер прогона'),{target:{value:'1'}});fireEvent.click(screen.getByRole('button',{name:'Прочитать прогон'}));await screen.findByText('Курсор реконструкции: 4');}
async function prepare(){await read();fireEvent.click(screen.getByLabelText(/Я понимаю, что это реконструкция/));fireEvent.click(screen.getByRole('button',{name:'Подготовить исходное действие'}));await screen.findByRole('button',{name:'Проверить действие'});}
function open(){fireEvent.click(screen.getByRole('button',{name:'Проверить действие'}));return screen.getByRole('dialog');}

async function lifecycleRecord(state:'signed'|'UNKNOWN'='UNKNOWN'):Promise<JournalRecord>{
 const f=fixture('pause'),n=f.native;
 const binding:LifecyclePacketBinding={schemaVersion:1,mode:'local-rehearsal',endpoint:n.endpoint,configuredProfile:f.review.profile,profileDigest:n.profile_digest,sourceDigest:n.source_digest,expectedCursor:n.expected_cursor,runId:n.run_id,intentId:n.intent_id,preparationId:n.preparation_id,originalIntent:f.intent,admittedContextSlot:n.admitted_context_slot,configSeq:n.config_seq,blockhash:n.blockhash,blockhashContextSlot:n.blockhash_context_slot,lastValidBlockHeight:n.last_valid_block_height,computeUnitPriceMicroLamports:n.compute_unit_price_micro_lamports,expectedMessageSha256:n.expected_message_sha256};
 const vector=corpus.vectors.find(row=>row.id==='pause-cu-price-0')!;
 const message=Uint8Array.from(Buffer.from(vector.message_hex,'hex')),signatureBytes=new Uint8Array(64).fill(7);
 const wire=new Uint8Array(getTransactionEncoder().encode({messageBytes:message,signatures:{[address(n.operator_wallet)]:signatureBytes}} as unknown as Transaction));
 const packet:SignedPacket={payer:n.operator_wallet,genesisHash:n.genesis,reviewFingerprint:f.review.fingerprint,wireBase64:Buffer.from(wire).toString('base64'),messageBase64:Buffer.from(message).toString('base64'),wireSha256:await hashBytes(wire),messageSha256:n.expected_message_sha256,requiredSigners:[n.operator_wallet],programAddress:n.program,blockhash:n.blockhash,lastValidBlockHeight:n.last_valid_block_height,packetVersion:3,lifecycleBinding:binding,signature:getBase58Decoder().decode(signatureBytes)};
 const serialized=JSON.stringify(packet);
 let record=reserveJournal({id:f.review.id,scope:f.review.scope,payer:packet.payer,genesisHash:packet.genesisHash,reviewFingerprint:packet.reviewFingerprint,messageSha256:packet.messageSha256,lifecycleBinding:binding},[]);
 record=commitJournalSigned(record,record.revision,serialized,await hashBytes(new TextEncoder().encode(serialized)));
 return state==='UNKNOWN'?transitionJournal(record,record.revision,'UNKNOWN'):record;
}

describe('operator panel — public/simulated controller boundary',()=>{
 it('keeps catalogue/read public and requires explicit consent and typed IDs before allocation',async()=>{
  const f=fixture(),ui=render(<DemoOperatorPanel controller={f.controller} canOperate={false} contextKey="source" unavailableReason="Нужен оператор"/>);
  await read();expect(f.methods.catalog).toHaveBeenCalledTimes(1);expect(f.methods.readRun).toHaveBeenCalledWith({run_id:'1',match_id:f.run.match_id,source_digest:f.run.source_digest});
  expect(screen.getByRole('button',{name:'Начать реконструкцию'}).hasAttribute('disabled')).toBe(true);expect(screen.getByText('Нужен оператор')).toBeTruthy();
  ui.rerender(<DemoOperatorPanel controller={f.controller} canOperate={true} contextKey="source"/>);await catalogue();
  fireEvent.change(screen.getByLabelText('Номер прогона'),{target:{value:'1'}});fireEvent.change(screen.getByLabelText('ID запроса запуска'),{target:{value:'start_1'}});
  expect(screen.getByRole('button',{name:'Начать реконструкцию'}).hasAttribute('disabled')).toBe(true);
  fireEvent.click(screen.getByLabelText(/Я понимаю, что это реконструкция/));fireEvent.click(screen.getByRole('button',{name:'Начать реконструкцию'}));
  await waitFor(()=>expect(f.methods.startRun).toHaveBeenCalledWith({run_id:'1',match_id:f.run.match_id,source_digest:f.run.source_digest,request_id:'start_1',expected_cursor:'0',consent_version:1}));
 });
 it.each(['0','01','-1','1.0','18446744073709551616',' 1'])('refuses malformed run ID %s without calling the controller',async value=>{
  const f=fixture();render(<DemoOperatorPanel controller={f.controller} canOperate contextKey={1}/>);await catalogue();
  fireEvent.change(screen.getByLabelText('Номер прогона'),{target:{value}});fireEvent.click(screen.getByRole('button',{name:'Прочитать прогон'}));
  expect(f.methods.readRun).not.toHaveBeenCalled();expect(screen.getByRole('button',{name:'Начать реконструкцию'}).hasAttribute('disabled')).toBe(true);
 });
 it('passes explicit advance sequence with the current cursor and request ID',async()=>{
  const f=fixture();render(<DemoOperatorPanel controller={f.controller} canOperate contextKey={1}/>);await read();fireEvent.click(screen.getByLabelText(/Я понимаю, что это реконструкция/));
  fireEvent.change(screen.getByLabelText('Продвинуть до seq'),{target:{value:'7'}});fireEvent.change(screen.getByLabelText('ID запроса продвижения'),{target:{value:'advance_7'}});fireEvent.click(screen.getByRole('button',{name:'Продвинуть реконструкцию'}));
  await waitFor(()=>expect(f.methods.advanceRun).toHaveBeenCalledWith({request_id:'advance_7',expected_cursor:'4',through_seq:'7',consent_version:1}));
 });
 it('surfaces controller rejection of future/source labels without making the run actionable',async()=>{
  const f=fixture();f.methods.readRun.mockRejectedValueOnce(Error('Недопустимая будущая метка источника'));
  render(<DemoOperatorPanel controller={f.controller} canOperate contextKey={1}/>);await catalogue();fireEvent.change(screen.getByLabelText('Номер прогона'),{target:{value:'1'}});fireEvent.click(screen.getByRole('button',{name:'Прочитать прогон'}));
  expect(await screen.findByRole('alert')).toHaveProperty('textContent',expect.stringContaining('Недопустимая будущая метка источника'));expect(f.methods.prepare).not.toHaveBeenCalled();
 });
 it.each([['create_then_pause','Создать рынок и приостановить','Создатель и паузер'],['pause','Приостановить приём','Паузер'],['fence','Закрыть прежнюю эпоху и приостановить','Паузер'],['extend_then_resume','Продлить допуск и возобновить приём','Паузер'],['resume','Возобновить приём','Паузер'],['resolve','Зафиксировать исход','Резолвер'],['void','Аннулировать рынок','Резолвер']])('reviews original %s action, exact terms and matching role',async(kind,label,role)=>{
  const f=fixture(kind);render(<DemoOperatorPanel controller={f.controller} canOperate contextKey={1}/>);await prepare();const dialog=within(open());
  expect(dialog.getByText(label)).toBeTruthy();expect(dialog.getByText(role)).toBeTruthy();expect(dialog.getByText('Will Participant 2 equalize before the end of the current half?')).toBeTruthy();
  expect(dialog.getByLabelText('Исходный рынок').textContent).toBe(f.intent.market_id);expect(dialog.getByLabelText('Источник').textContent).toBe('7');expect(dialog.getByLabelText('Fixture').textContent).toBe('91');
  expect(dialog.getByLabelText('Шаблон').textContent).toContain('1');expect(dialog.getByLabelText('Последняя допустимая высота блока').textContent).toBe('200');expect(dialog.getByText('Слот контекста не является слотом исполнения.')).toBeTruthy();
  if(f.intent.expected)expect(dialog.getByLabelText('Ожидаемая эпоха').textContent).toBe(String(f.intent.expected.epoch));
 });
 it('shows exact SOL debits, selected native CU policy, test asset and original model timing',async()=>{
  const f=fixture();render(<DemoOperatorPanel controller={f.controller} canOperate contextKey={1}/>);await prepare();const dialog=within(open());
  expect(dialog.getByLabelText('Комиссия сети').textContent).toBe('0.000005000 SOL');expect(dialog.getByLabelText('Rent').textContent).toBe('0.000060000 SOL');expect(dialog.getByLabelText('Всего SOL').textContent).toBe('0.000065000 SOL');expect(dialog.getByLabelText('Баланс плательщика').textContent).toBe('0.010000000 SOL');
  expect(dialog.getByLabelText('Цена CU').textContent).toBe('0 micro-lamports');expect(dialog.getByLabelText('Лимит CU').textContent).toBe('135000');expect(dialog.getByText(/Тестовый актив tUSDC/)).toBeTruthy();expect(dialog.getByText(/Время реконструкции — модель/)).toBeTruthy();
 });
 it('submits the exact captured review object once across duplicate clicks',async()=>{
  const f=fixture(),pending=deferred<JournalRecord>();f.methods.submit.mockImplementation(()=>pending.promise);
  render(<DemoOperatorPanel controller={f.controller} canOperate contextKey={1}/>);await prepare();open();const button=screen.getByRole('button',{name:'Подписать действие'});fireEvent.click(button);fireEvent.click(button);
  expect(f.methods.submit).toHaveBeenCalledTimes(1);expect(f.methods.submit.mock.calls[0]?.[0]).toBe(f.review);
  await act(async()=>pending.resolve(operationFixture('reserved',true)));expect(screen.queryByRole('dialog')).toBeNull();
 });
 it.each(['expired','wrong-role','debits','CU','lifetime'] as const)('does not submit when review readiness is %s',async fault=>{
  const f=fixture();if(fault==='wrong-role')f.methods.prepare.mockImplementation(async()=>{const review={...f.review,profile:{...f.review.profile,roles:{...f.review.profile.roles,creatorAuthority:f.review.program}}};f.setCurrent(review);return review;});
  if(fault==='debits')f.methods.prepare.mockImplementation(async()=>{const review={...f.review,solTotal:65001n};f.setCurrent(review);return review;});
  if(fault==='CU')f.methods.prepare.mockImplementation(async()=>{const review={...f.review,computeUnitPriceMicroLamports:'01'};f.setCurrent(review);return review;});
  if(fault==='lifetime')f.methods.prepare.mockImplementation(async()=>{const review={...f.review,lastValidBlockHeight:'01'};f.setCurrent(review);return review;});
  const ui=render(<DemoOperatorPanel controller={f.controller} canOperate contextKey={1}/>);await prepare();open();if(fault==='expired'){f.setCurrent(null);ui.rerender(<DemoOperatorPanel controller={f.controller} canOperate contextKey={1}/>);}
  const button=screen.getByRole('button',{name:'Подписать действие'});expect(button.hasAttribute('disabled')).toBe(true);fireEvent.click(button);expect(f.methods.submit).not.toHaveBeenCalled();
 });
 it('refuses malformed CU input before preparation',async()=>{
  const f=fixture();render(<DemoOperatorPanel controller={f.controller} canOperate contextKey={1}/>);await read();fireEvent.click(screen.getByLabelText(/Я понимаю, что это реконструкция/));fireEvent.change(screen.getByLabelText('Цена CU, micro-lamports'),{target:{value:'01'}});fireEvent.click(screen.getByRole('button',{name:'Подготовить исходное действие'}));expect(f.methods.prepare).not.toHaveBeenCalled();
 });
 it.each(['context','catalogue','logout','controller'] as const)('discards awaited preparation after %s changes',async change=>{
  const f=fixture(),pending=deferred<DemoLifecycleReview>();f.methods.prepare.mockImplementation(()=>pending.promise);const ui=render(<DemoOperatorPanel controller={f.controller} canOperate contextKey="a"/>);await read();fireEvent.click(screen.getByLabelText(/Я понимаю, что это реконструкция/));fireEvent.click(screen.getByRole('button',{name:'Подготовить исходное действие'}));
  if(change==='catalogue')fireEvent.change(screen.getByLabelText('Матч реконструкции'),{target:{value:'second-2026'}});
  else ui.rerender(<DemoOperatorPanel controller={change==='controller'?fixture().controller:f.controller} canOperate={change!=='logout'} contextKey={change==='context'?'b':'a'}/>);
  f.setCurrent(f.review);await act(async()=>pending.resolve(f.review));expect(screen.queryByRole('button',{name:'Проверить действие'})).toBeNull();expect(f.methods.submit).not.toHaveBeenCalled();
 });
 it('drops a prepared modal on logout and fences pending signature completion',async()=>{
  const f=fixture(),pending=deferred<JournalRecord>();f.methods.submit.mockImplementation(()=>pending.promise);const ui=render(<DemoOperatorPanel controller={f.controller} canOperate contextKey="a"/>);await prepare();open();fireEvent.click(screen.getByRole('button',{name:'Подписать действие'}));
  ui.rerender(<DemoOperatorPanel controller={f.controller} canOperate={false} contextKey="a"/>);expect(screen.queryByRole('dialog')).toBeNull();await act(async()=>pending.resolve(operationFixture('reserved',true)));expect(screen.queryByText(/успешно/i)).toBeNull();expect(screen.queryByRole('button',{name:'Проверить действие'})).toBeNull();
 });
 it('invalidates on unmount and never restores a late review',async()=>{
  const f=fixture(),pending=deferred<DemoLifecycleReview>();f.methods.prepare.mockImplementation(()=>pending.promise);const ui=render(<DemoOperatorPanel controller={f.controller} canOperate contextKey={1}/>);await read();fireEvent.click(screen.getByLabelText(/Я понимаю, что это реконструкция/));fireEvent.click(screen.getByRole('button',{name:'Подготовить исходное действие'}));const count=f.methods.invalidate.mock.calls.length;ui.unmount();await act(async()=>pending.resolve(f.review));expect(f.methods.invalidate.mock.calls.length).toBeGreaterThan(count);expect(f.methods.submit).not.toHaveBeenCalled();
 });
 it('keeps genuine UNKNOWN journal and public tracking separate from native account observations after logout',async()=>{
  const f=fixture('pause'),record=await lifecycleRecord();f.setRows([record]);const native={schema_version:1,label:'reconstruction',preparation:f.native,signature:JSON.parse(record.packet!).signature,wire_sha256:JSON.parse(record.packet!).wireSha256,transport:'Unknown',attempted:true,accounts_satisfied:true,observation_context_slot:'199',persisted_source_eligible:false} as DemoLifecycleStatus;
  f.methods.track.mockResolvedValue({record,native,nativeUnavailable:false});render(<DemoOperatorPanel controller={f.controller} canOperate={false} contextKey={1}/>);await screen.findByText('UNKNOWN');fireEvent.click(screen.getByRole('button',{name:'Check status'}));
  await screen.findByText('Состояние транспорта backend: Unknown');expect(screen.getByText('Постусловия аккаунтов: наблюдались')).toBeTruthy();expect(screen.getByText(/Контекст наблюдения: слот 199/)).toBeTruthy();expect(screen.getByText('UNKNOWN')).toBeTruthy();expect(screen.queryByText('RPCaccepted')).toBeNull();expect(screen.queryByText('finalized')).toBeNull();
  expect(f.methods.track).toHaveBeenCalledWith(record.id);expect(f.methods.prepare).not.toHaveBeenCalled();expect(f.methods.submit).not.toHaveBeenCalled();expect(screen.getByRole('button',{name:/Повторить отправку сохранённых байтов/}).hasAttribute('disabled')).toBe(true);
 });
 it.each(['signed','UNKNOWN'] as const)('only explicitly resends saved lifecycle bytes in %s',async state=>{
  const f=fixture(),record=await lifecycleRecord(state);f.setRows([record]);f.methods.resend.mockResolvedValue(record);render(<DemoOperatorPanel controller={f.controller} canOperate contextKey={1}/>);await waitFor(()=>expect(screen.getByLabelText('State').textContent).toBe(state));expect(f.methods.resend).not.toHaveBeenCalled();fireEvent.click(screen.getByRole('button',{name:/Повторить отправку сохранённых байтов/}));await waitFor(()=>expect(f.methods.resend).toHaveBeenCalledWith(record.id));expect(f.methods.prepare).not.toHaveBeenCalled();expect(f.methods.submit).not.toHaveBeenCalled();expect(screen.getByLabelText('State').textContent).toBe(state);
 });
 it('does not offer lifecycle resend for a generic or unsigned UNKNOWN record',async()=>{
  const f=fixture();f.setRows([operationFixture('reserved',true)]);render(<DemoOperatorPanel controller={f.controller} canOperate contextKey={1}/>);await screen.findByText('UNKNOWN');expect(screen.queryByRole('button',{name:/Повторить отправку сохранённых байтов/})).toBeNull();
 });
});
