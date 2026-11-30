/** Read-only configured projection and immutable source admission. */
import {address,getAddressEncoder,getBase58Encoder,getBase58Decoder,getProgramDerivedAddress,type Address,type ReadonlyUint8Array} from '@solana/kit';
import {MarketsProjectionSchema,MarketProjectionSchema,QuestionSchema,SyntheticTermsSchema,type MarketsProjection,type MarketProjection,type Question} from './generated/api/index.js';
import {FinancialPageSchema,type FinancialPage,type FinancialRow} from './generated/api/index.js';
import {FLASHPOINT_MARKET_PROGRAM_ADDRESS} from './generated/programs/index.js';
import {AnalyticsSnapshotSchema,type AnalyticsSnapshot,type AnalyticsRow,type MarketAnalyticsSnapshot,type WalletAnalyticsSnapshot} from './generated/api/index.js';
import {AnalyticsSnapshotV2Schema,AnalyticsV2ProblemSchema,type AnalyticsSnapshotV2,type AnalyticsRowV2,type AnalyticsOutcomeReceipt,type AnalyticsRequestedBuy,type AnalyticsOpening,type SocialShareCard} from './generated/api/index.js';
import {parseBoundedWireJson} from '../examples/direct.js';
import {marketAccount,type WireAccount} from './accounts.js';
import {fingerprint} from './quote.js';
export type ImmutableTerms=Readonly<{question:string;period:string;rules:string;outcomes:readonly Readonly<{index:number;label:string}>[];score:readonly [number,number]|null;evidence:'tracking-only'|'simulated';termsHash:string;marketId:string}>;
export type NativeTermsInput=Readonly<Pick<MarketProjection,'market_id'|'question_key'|'terms_hash'|'original_terms'>>;
export function readEndpoint(value:string):string {
 if(typeof value!=='string'||!/^http:\/\/(?:127\.0\.0\.1|\[::1\]):[1-9][0-9]{0,4}$/.test(value))throw Error('Exact literal localhost API required');
 const u=new URL(value);if(Number(u.port||80)>65535||u.username||u.password||u.search||u.hash||u.pathname!=='/')throw Error('Invalid API endpoint');return value;
}
/** Explicit edge configuration only; response headers never select this origin. */
export function publicApiEndpoint(value:string):string {
 if(typeof value!=='string'||!/^https:\/\/[a-z0-9.-]+(?::[1-9][0-9]{0,4})?$/.test(value))throw Error('Exact public HTTPS API required');
 const u=new URL(value),host=u.hostname,labels=host.split('.');
 if(u.origin!==value||host.length>253||labels.length<2||!/[a-z]/.test(labels.at(-1)![0]!)||host==='localhost'||host.endsWith('.localhost')||labels.some(label=>label.length>63||! /^[a-z0-9](?:[a-z0-9-]*[a-z0-9])?$/.test(label))||u.username||u.password||u.search||u.hash||u.pathname!=='/')throw Error('Exact public HTTPS API required');
 return value;
}
declare const publicApiProfileBrand:unique symbol;
/** This profile selects transport only; it grants no wallet or lifecycle authority. */
export type PublicApiProfile=Readonly<{mode:'public-behind-edge';endpoint:string;[publicApiProfileBrand]:true}>;
export type ApiEndpoint=string|PublicApiProfile;
const publicApiProfiles=new WeakMap<PublicApiProfile,string>();
export function createPublicApiProfile(endpoint:string):PublicApiProfile {
 const captured=publicApiEndpoint(endpoint),profile=Object.freeze({mode:'public-behind-edge' as const,endpoint:captured}) as PublicApiProfile;
 publicApiProfiles.set(profile,captured);return profile;
}
/** A literal-localhost endpoint is the local rehearsal keeper: its single owned
 * Main serves custody-checked reads one at a time, so a parallel page load waits
 * in its queue (FP-058). A public edge keeps the 10 s bound. */
export function readTimeoutMs(endpoint:ApiEndpoint):number {return typeof endpoint==='string'?45_000:10_000;}
/** Only a profile minted in this module can opt out of literal localhost. */
export function resolveApiEndpoint(endpoint:ApiEndpoint):string {
 if(typeof endpoint==='string')return readEndpoint(endpoint);
 const captured=endpoint!==null&&typeof endpoint==='object'?publicApiProfiles.get(endpoint):undefined;
 if(captured===undefined)throw Error('Configured public API profile required');
 return captured;
}
export async function readMarkets(endpoint:ApiEndpoint,options:{fetch?:typeof fetch;signal?:AbortSignal}={}):Promise<MarketsProjection> {
 const url=resolveApiEndpoint(endpoint);const response=await (options.fetch??fetch)(url+'/markets',{method:'GET',credentials:'omit',redirect:'error',referrerPolicy:'no-referrer',signal:options.signal??AbortSignal.timeout(10_000)});
 if(!response.ok||response.type==='opaque'||!response.headers.get('content-type')?.toLowerCase().startsWith('application/json')||!response.body)throw Error('Market service unavailable');
 const reader=response.body.getReader();let length=0;const chunks:Uint8Array[]=[];
 try{for(;;){const row=await reader.read();if(row.done)break;if(row.value.length>1_048_576-length){await reader.cancel();throw Error('Projection bounds');}length+=row.value.length;chunks.push(row.value);}}finally{reader.releaseLock();}
 const bytes=new Uint8Array(length);let offset=0;for(const chunk of chunks){bytes.set(chunk,offset);offset+=chunk.length;}
 const value=MarketsProjectionSchema.parse(JSON.parse(new TextDecoder('utf-8',{fatal:true}).decode(bytes)));
 if(!value.read_only||!value.cache)throw Error('Unexpected projection capability');
 if(new Set(value.markets.map(m=>m.market_id)).size!==value.markets.length)throw Error('Duplicate market identity');
 for(const market of value.markets)if(market.original_terms.source_id!==value.source_id||market.original_terms.fixture_id!==value.fixture_id||market.observed&&market.observed.outcome_shares_q64.length!==market.original_terms.k)throw Error('Projection binding mismatch');
 return value;
}
const text=new TextEncoder();
const hex=(bytes:ReadonlyUint8Array|readonly number[])=>Array.from(bytes,b=>b.toString(16).padStart(2,'0')).join('');
function unhex(s:string):Uint8Array {if(!/^(?:[0-9a-f]{2})+$/.test(s))throw Error('Canonical hex required');return Uint8Array.from(s.match(/../g)!,s=>parseInt(s,16));}
function le(n:number|bigint,size:number):Uint8Array {let v=BigInt(n);if(v<0||v>=1n<<BigInt(size*8))throw Error('Integer bounds');const out=new Uint8Array(size);for(let i=0;i<size;i++){out[i]=Number(v&255n);v>>=8n;}return out;}
function concat(...parts:Uint8Array[]):Uint8Array {const out=new Uint8Array(parts.reduce((n,p)=>n+p.length,0));let i=0;for(const p of parts){out.set(p,i);i+=p.length;}return out;}
const digest=(domain:string,...parts:Uint8Array[])=>fingerprint(concat(text.encode(domain),...parts));
async function identity(source:number,fixture:string,template:number,version:number,q:string,birth:string){return digest('flashpoint:market:v1',le(source,1),le(BigInt(fixture),8),le(template,2),le(version,2),unhex(q),unhex(birth));}
function canonicalQuestionBytes(input:Readonly<Question>):Uint8Array {
 const keys=['version','side','period','predicate','cutoff'];
 if(!input||typeof input!=='object'||Object.getPrototypeOf(input)!==Object.prototype)throw Error('Closed canonical question required');
 const descriptors=Object.getOwnPropertyDescriptors(input);
 if(Reflect.ownKeys(input).length!==keys.length||keys.some(key=>!Object.hasOwn(descriptors,key))||Object.values(descriptors).some(d=>!d.enumerable||!('value' in d)))throw Error('Closed canonical question required');
 const q=QuestionSchema.parse(input);
 if(q.version!==1||q.cutoff!==0||(q.predicate===0?q.side!==1&&q.side!==2:q.side!==0))throw Error('Unsupported question semantics');
 return concat(le(q.version,2),le(q.side,1),le(q.period,1),le(q.predicate,1),le(q.cutoff,1));
}
/** Sole QuestionSpecV1 semantic digest owner, shared by native terms and receipts. */
export async function canonicalQuestionKey(input:Readonly<Question>):Promise<string> {
 return digest('flashpoint:qkey:v1',canonicalQuestionBytes(input));
}
const NativeTermsInputSchema=MarketProjectionSchema.pick({market_id:true,question_key:true,terms_hash:true,original_terms:true});
export function verifyNativeTerms(input:MarketProjection):Promise<ImmutableTerms>;
export function verifyNativeTerms(input:NativeTermsInput,options:Readonly<{mode:'direct'}>):Promise<ImmutableTerms>;
export async function verifyNativeTerms(input:MarketProjection|NativeTermsInput,options?:Readonly<{mode:'direct'}>):Promise<ImmutableTerms> {
 const row=(options?.mode==='direct'?NativeTermsInputSchema:MarketProjectionSchema).parse(input),t=row.original_terms,q=t.question;
 if(t.schema_version!==1||t.rule_version!==1||t.local_finality_policy_version!==1||t.template_version!==1||q.version!==1||q.cutoff!==0)throw Error('Unknown immutable terms version');
 const binary=q.predicate===0;
 if(binary?(q.side!==1&&q.side!==2||t.template_id!==1||t.k!==2||t.outcome_order.join(',')!=='0,1,255'):(q.side!==0||t.template_id!==2||t.k!==3||t.outcome_order.join(',')!=='0,1,2'))throw Error('Terms semantics mismatch');
 const qb=canonicalQuestionBytes(q);
 const expectedBirth=concat(le(BigInt(t.original_action_id),8),new Uint8Array(24));if(hex(expectedBirth)!==t.birth_ref)throw Error('Birth reference mismatch');
 const canonical=concat(le(t.schema_version,2),le(t.rule_version,2),le(t.local_finality_policy_version,2),le(t.source_id,1),le(BigInt(t.fixture_id),8),le(t.template_id,2),le(t.template_version,2),qb,le(t.k,1),Uint8Array.from(t.outcome_order),unhex(t.birth_ref),le(BigInt(t.opening_seq),8),le(BigInt(t.opening_clock_ms),8),le(BigInt(t.original_action_id),8),le(t.observed_birth_score[0]!,4),le(t.observed_birth_score[1]!,4));
 if(canonical.length!==93||hex(canonical)!==t.canonical_hex||await canonicalQuestionKey(q)!==row.question_key||await digest('flashpoint:terms:v1',canonical)!==row.terms_hash||await identity(t.source_id,t.fixture_id,t.template_id,t.template_version,row.question_key,t.birth_ref)!==row.market_id)throw Error('Immutable terms identity mismatch');
 const period=`Half ${q.period}`;
 return Object.freeze({question:binary?`Will Participant ${q.side} equalize before the end of the current half?`:'Who will score the next goal before the end of the current half?',period,rules:binary?'At least one confirmed tie after opening in the current half. Cancellations or a false premise follow VOID rules.':'The next confirmed goal in the current half; no goal is a separate outcome. Cancellations or a false premise follow VOID rules.',outcomes:Object.freeze((binary?['Yes','No']:['Participant 1','Participant 2','No goal']).map((label,index)=>Object.freeze({index,label}))),score:Object.freeze([t.observed_birth_score[0]!,t.observed_birth_score[1]!] as const),evidence:'tracking-only',termsHash:row.terms_hash,marketId:row.market_id});
}
function canonical(value:unknown):string {
 if(Array.isArray(value))return '['+value.map(canonical).join(',')+']';
 if(value!==null&&typeof value==='object')return '{'+Object.entries(value).sort(([a],[b])=>a<b?-1:a>b?1:0).map(([k,v])=>JSON.stringify(k)+':'+canonical(v)).join(',')+'}';
 return JSON.stringify(value);
}
export async function verifySyntheticTerms(bytes:string,account:WireAccount,key:Address,program:Address):Promise<ImmutableTerms> {
 if(typeof bytes!=='string'||bytes.length>8192||!/^[\x20-\x7e]+$/.test(bytes))throw Error('Unknown synthetic terms');
 const t=SyntheticTermsSchema.parse(JSON.parse(bytes));if(canonical(t)!==bytes||t.outcomes.some((v,i)=>v.index!==i||v.label!==`Outcome ${i+1}`))throw Error('Noncanonical synthetic terms');
 const m=marketAccount(account,key,program),hash=await digest('flashpoint:terms:v1',text.encode(bytes)),id=await identity(t.source_id,t.fixture_id,t.template_id,t.template_version,t.question_key,t.birth_ref);
 const [pda,bump]=await getProgramDerivedAddress({programAddress:program,seeds:[text.encode('market'),unhex(id)]});
 if(pda!==key||m.bump!==bump||m.k!==t.k||m.sourceId!==t.source_id||m.fixtureId!==BigInt(t.fixture_id)||m.templateId!==t.template_id||m.templateVersion!==t.template_version||hex(m.marketId)!==id||hex(m.questionKey)!==t.question_key||hex(m.birthRef)!==t.birth_ref||hex(m.termsHash)!==hash)throw Error('Synthetic account binding mismatch');
 return Object.freeze({question:t.question,period:t.period,rules:t.rules,outcomes:Object.freeze(t.outcomes.map(v=>Object.freeze({...v}))),score:null,evidence:'simulated',termsHash:hash,marketId:id});
}

/** Current-chain source admission is independent of REST availability. */
export async function verifyChainTerms(account:WireAccount,program:string,terms:ImmutableTerms) {
 const owner=address(program),m=marketAccount(account,account.address,owner);
 const [key,bump]=await getProgramDerivedAddress({programAddress:owner,seeds:[text.encode('market'),m.marketId]});
 if(account.address!==key||m.bump!==bump||hex(m.termsHash)!==terms.termsHash||hex(m.marketId)!==terms.marketId||m.k!==terms.outcomes.length)throw Error('Current market binding mismatch');
 return m;
}

export type FinancialPeriod = '7d'|'all-time'|'match';
export type FinancialMetric = 'profit'|'roi';
/** A continuation is minted only from a validated page and cannot be rebound. */
export type FinancialReadCursor = Readonly<{value:string}>;
export type FinancialReadOptions = Readonly<{
 period?:FinancialPeriod;sourceId?:string;fixtureId?:string;limit?:number;
 cursor?:FinancialReadCursor;fetch?:typeof fetch;signal?:AbortSignal;
 /** Millisecond clock injection for deterministic local fixtures. */
 now?:()=>number;
}>;
export type FinancialLeaderboardOptions = FinancialReadOptions & Readonly<{metric?:FinancialMetric}>;
export type FinancialReadResult = Readonly<{page:FinancialPage;next:FinancialReadCursor|null}>;
type FinancialKind = 'history'|'portfolio'|'leaderboard';
type CursorBinding = Readonly<{profile:PublicApiProfile|null;context:string;snapshot:string;metadata:string;expiresAt:bigint;seen:ReadonlySet<string>;count:number;last:Readonly<{wallet:string;profit:string|null;roi:Readonly<{numerator:string;denominator:string}>|null}>|null}>;
const financialCursors = new WeakMap<FinancialReadCursor,CursorBinding>();
const maxU64 = (1n<<64n)-1n;
function canonicalUnsigned(value:unknown,max:bigint):string {
 if(typeof value!=='string'||!/^(0|[1-9][0-9]*)$/.test(value)||value.length>39||BigInt(value)>max)throw Error('Canonical bounded decimal required');
 return value;
}
function canonicalWallet(value:unknown):string {
 if(typeof value!=='string')throw Error('Canonical wallet required');
 return address(value);
}
function clockSeconds(clock:()=>number):bigint {
 const value=clock();if(!Number.isSafeInteger(value)||value<0)throw Error('Invalid read clock');return BigInt(Math.floor(value/1000));
}
function signedTime(value:string):bigint {
 const n=BigInt(value);if(n<-(1n<<63n)||n>(1n<<63n)-1n)throw Error('Unix seconds outside i64');return n;
}
function pageMetadata(page:FinancialPage):string {
 return canonical({version:page.version,period:page.period,metric:page.metric,as_of:page.as_of,as_of_unix:page.as_of_unix,commitment:page.commitment,availability:page.availability,coverage:page.coverage,units:page.units,total_rows:page.total_rows,excluded_wallets:page.excluded_wallets,expires_at:page.expires_at});
}
function financialContext(endpoint:string,kind:FinancialKind,wallet:string|null,options:FinancialLeaderboardOptions) {
 if(!options||typeof options!=='object'||Array.isArray(options))throw Error('Invalid financial options');
 const keys=['period','sourceId','fixtureId','limit','cursor','fetch','signal','now',...(kind==='leaderboard'?['metric']:[])];
 if(Object.keys(options).some(key=>!keys.includes(key)))throw Error('Unknown financial option');
 const period=options.period??'7d',metric=kind==='leaderboard'?(options.metric??'profit'):'profit',limit=options.limit??25;
 if(!['7d','all-time','match'].includes(period)||!['profit','roi'].includes(metric)||!Number.isInteger(limit)||limit<1||limit>100)throw Error('Invalid financial query');
 const params=new URLSearchParams();params.set('period',period);
 let wirePeriod:string=period;
 if(period==='match'){
  const source=canonicalUnsigned(options.sourceId,255n),fixture=canonicalUnsigned(options.fixtureId,maxU64);
  params.set('source_id',source);params.set('fixture_id',fixture);wirePeriod=`match:${source}:${fixture}`;
 }else if(options.sourceId!==undefined||options.fixtureId!==undefined)throw Error('Match context without match period');
 params.set('limit',String(limit));if(kind==='leaderboard')params.set('metric',metric);
 const context=canonical({endpoint,kind,wallet,period:wirePeriod,metric,limit});
 return {params,context,period:wirePeriod,metric,limit};
}
const guardedAmounts = ['gross','profit','roi','resolved_count','void_refunded_volume','buy_count','winnings','cashback','entitlement','paid','claimable','refund','referral'] as const;
const requiredAmounts = guardedAmounts.filter(key=>key!=='roi'&&key!=='referral');
export function validateFinancialRow(row:FinancialRow,kind:FinancialKind,wallet:string|null,period:string) {
 canonicalWallet(row.wallet);if(row.market!==null)canonicalWallet(row.market);
 if(row.kind!==kind||wallet!==null&&row.wallet!==wallet)throw Error('Financial row context mismatch');
 if(row.terminal_time!==null)signedTime(row.terminal_time);
 if(row.availability==='unavailable'){
  if(kind==='leaderboard'||!row.unknown_reasons.length||guardedAmounts.some(key=>row[key]!==null))throw Error('Unavailable row exposes partial financial values');
 }else{
  if(row.unknown_reasons.length||requiredAmounts.some(key=>row[key]===null))throw Error('Incomplete available financial row');
  if(row.roi!==null&&(row.roi.numerator!==row.profit||row.roi.denominator!==row.gross))throw Error('Exact ROI basis mismatch');
  if(row.roi===null&&row.gross!=='0'&&row.status!=='void')throw Error('Missing exact ROI');
 }
 if(kind==='history'){
  if(row.market===null||row.source_id===null||row.fixture_id===null||row.status===null||row.referral!==null)throw Error('History identity incomplete');
  if(period==='7d'&&row.terminal_time===null&&row.availability==='available')throw Error('Missing UTC history time');
  if(period.startsWith('match:')&&period!==`match:${row.source_id}:${row.fixture_id}`)throw Error('Match history context mismatch');
  if(row.status==='void'&&(row.roi!==null||row.availability==='available'&&row.profit!=='0'))throw Error('VOID enters resolved ROI');
 }else if([row.market,row.source_id,row.fixture_id,row.status,row.terminal_time].some(value=>value!==null))throw Error('Aggregate exposes a market identity');
}
function financialOrder(left:Readonly<{wallet:string;profit:string|null;roi:Readonly<{numerator:string;denominator:string}>|null}>,right:Readonly<{wallet:string;profit:string|null;roi:Readonly<{numerator:string;denominator:string}>|null}>,metric:FinancialMetric):number {
 const a=metric==='profit'?BigInt(left.profit!):BigInt(left.roi!.numerator)*BigInt(right.roi!.denominator);
 const b=metric==='profit'?BigInt(right.profit!):BigInt(right.roi!.numerator)*BigInt(left.roi!.denominator);
 return a>b?-1:a<b?1:left.wallet<right.wallet?-1:left.wallet>right.wallet?1:0;
}
async function readFinancial(endpoint:ApiEndpoint,kind:FinancialKind,wallet:string|null,options:FinancialLeaderboardOptions):Promise<FinancialReadResult> {
 const base=resolveApiEndpoint(endpoint),profile=typeof endpoint==='string'?null:endpoint,query=financialContext(base,kind,wallet,options),clock=options.now??Date.now;
 const now=clockSeconds(clock);let binding:CursorBinding|undefined;
 if(options.cursor!==undefined){
  if(!options.cursor||typeof options.cursor!=='object')throw Error('Unbound financial cursor');
  binding=financialCursors.get(options.cursor);
  if(!binding||binding.profile!==profile||binding.context!==query.context||now>=binding.expiresAt)throw Error('Financial cursor context or expiry refused');
  query.params.set('cursor',options.cursor.value);
 }
 const path=kind==='portfolio'?`/v1/wallets/${wallet}/portfolio`:kind==='history'?'/v1/history':'/v1/leaderboard';
 const response=await (options.fetch??fetch)(base+path+'?'+query.params.toString(),{method:'GET',credentials:'omit',redirect:'error',referrerPolicy:'no-referrer',signal:options.signal??AbortSignal.timeout(10_000)});
 if(!response.ok||response.type==='opaque'||!response.headers.get('content-type')?.toLowerCase().startsWith('application/json')||!response.body)throw Error('Financial service unavailable');
 const reader=response.body.getReader();let length=0;const chunks:Uint8Array[]=[];
 try{for(;;){const chunk=await reader.read();if(chunk.done)break;if(chunk.value.length>16*1024*1024-length){await reader.cancel();throw Error('Financial projection bounds');}length+=chunk.value.length;chunks.push(chunk.value);}}finally{reader.releaseLock();}
 const bytes=new Uint8Array(length);let offset=0;for(const chunk of chunks){bytes.set(chunk,offset);offset+=chunk.length;}
 const page=FinancialPageSchema.parse(JSON.parse(new TextDecoder('utf-8',{fatal:true}).decode(bytes)));
 signedTime(page.as_of_unix);
 if(page.period!==query.period||page.metric!==query.metric||page.rows.length>query.limit||BigInt(page.total_rows)<BigInt(page.rows.length)||BigInt(page.total_rows)>10000n||BigInt(page.excluded_wallets)>10000n)throw Error('Financial page query context mismatch');
 if(page.coverage.as_of!==page.as_of||page.coverage.complete&&page.coverage.unknown_reasons.length||page.availability==='available'&&!page.coverage.complete)throw Error('Financial coverage mismatch');
 let previousEnd:bigint|null=null;
 for(const interval of page.coverage.intervals){const from=BigInt(interval.from),to=BigInt(interval.to);if(from>to||to>BigInt(page.as_of)||previousEnd!==null&&from<=previousEnd)throw Error('Invalid coverage interval');previousEnd=to;}
 if(page.availability==='unavailable'&&!page.coverage.unknown_reasons.length)throw Error('Unavailable page lacks a reason');
 const seen=new Set<string>(binding?.seen);
 for(const row of page.rows){validateFinancialRow(row,kind,wallet,query.period);const identity=kind==='history'?`${row.market}:${row.wallet}`:row.wallet;if(seen.has(identity))throw Error('Duplicate financial row');seen.add(identity);}
 if(page.availability==='available'&&page.rows.some(row=>row.availability==='unavailable'))throw Error('Partial page marked available');
 if(kind==='portfolio'&&(page.rows.length!==1||page.total_rows!=='1'))throw Error('Portfolio cardinality mismatch');
 if(kind!=='leaderboard'&&page.excluded_wallets!=='0')throw Error('Excluded competitors in non-ranking page');
 if(kind==='leaderboard'){
  if(query.metric==='roi'&&page.rows.some(row=>row.roi===null))throw Error('Unknown ROI competitor');
  if(binding?.last&&page.rows[0]&&financialOrder(binding.last,page.rows[0],query.metric as FinancialMetric)>=0)throw Error('Financial continuation order mismatch');
  for(let i=1;i<page.rows.length;i++)if(financialOrder(page.rows[i-1]!,page.rows[i]!,query.metric as FinancialMetric)>=0)throw Error('Financial leaderboard order mismatch');
 }
 const expiresAt=BigInt(page.expires_at),metadata=pageMetadata(page),receiptNow=clockSeconds(clock);
 if(expiresAt<=receiptNow||expiresAt>receiptNow+300n)throw Error('Financial snapshot expiry refused');
 if(binding&&(binding.snapshot!==page.snapshot_id||binding.metadata!==metadata))throw Error('Financial snapshot changed during pagination');
 const count=(binding?.count??0)+page.rows.length;
 if(BigInt(count)>BigInt(page.total_rows)||page.next_cursor===null&&BigInt(count)!==BigInt(page.total_rows))throw Error('Financial pagination count mismatch');
 if(page.next_cursor!==null&&(page.rows.length!==query.limit||BigInt(page.total_rows)<=BigInt(count)||page.next_cursor===options.cursor?.value))throw Error('Invalid financial continuation');
 let next:FinancialReadCursor|null=null;
 if(page.next_cursor!==null){const row=page.rows.at(-1)!;next=Object.freeze({value:page.next_cursor});financialCursors.set(next,{profile,context:query.context,snapshot:page.snapshot_id,metadata,expiresAt,seen,count,last:{wallet:row.wallet,profit:row.profit,roi:row.roi===null?null:{...row.roi}}});}
 return Object.freeze({page,next});
}
export async function readHistory(endpoint:ApiEndpoint,options:FinancialReadOptions={}):Promise<FinancialReadResult> {return readFinancial(endpoint,'history',null,options);}
export async function readPortfolio(endpoint:ApiEndpoint,wallet:string,options:FinancialReadOptions={}):Promise<FinancialReadResult> {return readFinancial(endpoint,'portfolio',canonicalWallet(wallet),options);}
export async function readLeaderboard(endpoint:ApiEndpoint,options:FinancialLeaderboardOptions={}):Promise<FinancialReadResult> {return readFinancial(endpoint,'leaderboard',null,options);}

/** Public analytics is read-only and never gates on social profile consent. */
export type MarketAnalyticsView='history'|'holders'|'positions'|'activity'|'results';
export type WalletAnalyticsView='positions'|'activity'|'history'|'summary';
export type MarketAnalyticsMetric='multiple'|'profit';
export type AnalyticsReadCursor=Readonly<{value:string}>;
export type AnalyticsReadOptions=Readonly<{
 period?:FinancialPeriod;sourceId?:string;fixtureId?:string;limit?:number;
 snapshot?:string;cursor?:AnalyticsReadCursor;fetch?:typeof fetch;signal?:AbortSignal;now?:()=>number;
}>;
export type MarketAnalyticsReadOptions=AnalyticsReadOptions&Readonly<{view:MarketAnalyticsView;outcome?:number;metric?:MarketAnalyticsMetric}>;
export type WalletAnalyticsReadOptions=AnalyticsReadOptions&Readonly<{view:WalletAnalyticsView}>;
const analyticsHex=/^[0-9a-f]{64}$/;
type AnalyticsContext=Readonly<{root:string;context:string;params:URLSearchParams;period:string;view:string;metric:string|null;outcome:number|null;limit:number}>;
function analyticsContext(endpoint:string,kind:'market'|'wallet',identity:string,options:MarketAnalyticsReadOptions|WalletAnalyticsReadOptions,protocol:1|2):AnalyticsContext {
 if(!options||typeof options!=='object'||Array.isArray(options)||Object.getPrototypeOf(options)!==Object.prototype)throw Error('Invalid analytics options');
 const keys=['view','period','sourceId','fixtureId','limit','snapshot','cursor','fetch','signal','now',...(kind==='market'?['outcome','metric']:[])];
 if(Reflect.ownKeys(options).some(key=>typeof key!=='string'||!keys.includes(key))||Object.values(Object.getOwnPropertyDescriptors(options)).some(value=>!value.enumerable||!('value' in value)))throw Error('Unknown analytics option');
 const market=kind==='market'?options as MarketAnalyticsReadOptions:null;
 const view=options.view,period=options.period??'all-time',limit=options.limit??50;
 if(!(kind==='market'?['history','holders','positions','activity','results']:['positions','activity','history','summary']).includes(view)||!['7d','all-time','match'].includes(period)||!Number.isSafeInteger(limit)||limit<1||limit>100)throw Error('Invalid analytics query');
 if(kind==='market'&&period!=='all-time'||kind==='wallet'&&['positions','activity'].includes(view)&&period==='7d')throw Error('Analytics period not supported for view');
 if(market?.outcome!==undefined&&(!['history','holders'].includes(view)||!Number.isSafeInteger(market.outcome)||market.outcome<0||market.outcome>7))throw Error('Analytics outcome refused');
 if(market?.metric!==undefined&&(view!=='results'||!['multiple','profit'].includes(market.metric)))throw Error('Analytics metric refused');
 if(options.fetch!==undefined&&typeof options.fetch!=='function'||options.now!==undefined&&typeof options.now!=='function'||options.signal!==undefined&&!(options.signal instanceof AbortSignal))throw Error('Invalid analytics transport option');
 if(options.snapshot!==undefined&&(typeof options.snapshot!=='string'||!analyticsHex.test(options.snapshot)))throw Error('Invalid analytics snapshot');
 const params=new URLSearchParams({view,period,limit:String(limit)});let wirePeriod:string=period;
 if(period==='match'){
  const source=canonicalUnsigned(options.sourceId,255n),fixture=canonicalUnsigned(options.fixtureId,maxU64);
  params.set('source_id',source);params.set('fixture_id',fixture);wirePeriod=`match:${source}:${fixture}`;
 }else if(options.sourceId!==undefined||options.fixtureId!==undefined)throw Error('Match context without match period');
 const metric=view==='results'?(market?.metric??'multiple'):null,outcome=market?.outcome??(view==='holders'?0:null);
 if(metric!==null)params.set('metric',metric);if(outcome!==null)params.set('outcome',String(outcome));
 const root=canonical({endpoint,kind,identity,protocol,model:protocol}),context=canonical({root,view,period:wirePeriod,metric,outcome,limit,threshold:metric==='multiple'?'10000000':null});
 if(options.snapshot!==undefined)params.set('snapshot',options.snapshot);
 return {root,context,params,period:wirePeriod,view,metric,outcome,limit};
}
/** Reuses the existing closed JSON scanner, which also rejects duplicate keys.
 * Its 2MiB ceiling is stricter than the server's 16MiB retained-snapshot bound.
 */
async function analyticsTransport(endpoint:string,path:string,options:AnalyticsReadOptions,protocol:1|2,timeoutMs:number):Promise<unknown> {
 const parent=options.signal;parent?.throwIfAborted();
 const controller=new AbortController();let reader:ReadableStreamDefaultReader<Uint8Array>|undefined,response:Response|undefined,finished=false;
 let rejectAbort:(reason:unknown)=>void=()=>{};
 const aborted=new Promise<never>((_resolve,reject)=>{rejectAbort=reject;});
 const abort=()=>{controller.abort();rejectAbort(Error('Analytics request aborted'));void reader?.cancel().catch(()=>{});};
 parent?.addEventListener('abort',abort,{once:true});const timer=setTimeout(abort,timeoutMs);
 try{return await Promise.race([aborted,(async()=>{
  response=await (options.fetch??fetch)(endpoint+path,{method:'GET',credentials:'omit',redirect:'error',referrerPolicy:'no-referrer',signal:controller.signal});
  if(controller.signal.aborted){void response.body?.cancel().catch(()=>{});throw Error('Analytics request aborted');}
  const problem=protocol===2&&[400,404,503].includes(response.status);
   const contentType=problem?/^application\/problem\+json(?:\s*;\s*charset=utf-8)?$/i:/^application\/json(?:\s*;\s*charset=utf-8)?$/i;
   if(response.status!==200&&!problem||response.redirected||response.type==='opaque'||response.type==='opaqueredirect'||!response.body||!contentType.test(response.headers.get('content-type')??'')||response.headers.has('transfer-encoding'))throw Error('Analytics service unavailable');
  const length=response.headers.get('content-length');if(length!==null&&(!/^(0|[1-9][0-9]*)$/.test(length)||length.length>8||BigInt(length)>2n*1024n*1024n))throw Error('Analytics projection bounds');
  reader=response.body.getReader();const decoder=new TextDecoder('utf-8',{fatal:true,ignoreBOM:true});let size=0,content='';
  for(;;){const chunk=await reader.read();controller.signal.throwIfAborted();if(chunk.done){finished=true;break;}size+=chunk.value.byteLength;if(size>2*1024*1024)throw Error('Analytics projection bounds');content+=decoder.decode(chunk.value,{stream:true});}
  content+=decoder.decode();if(length!==null&&BigInt(length)!==BigInt(size))throw Error('Analytics content length mismatch');
  const value=parseBoundedWireJson(content);controller.signal.throwIfAborted();
   if(problem){
    const parsed=AnalyticsV2ProblemSchema.safeParse(value);if(!parsed.success)throw Error('Analytics service unavailable');
    const body=parsed.data,status=response.status,title=status===400?'Bad Request':status===404?'Not Found':'Service Unavailable';
    if(body.status!==status||body.title!==title||(status===400?body.code!=='invalid_request':status===404?body.code!=='unavailable':!['unavailable','integrity_incident'].includes(body.code)))throw Error('Analytics service unavailable');
    throw new AnalyticsApiError(status,body.code);
   }return value;
 })()]);}finally{
  clearTimeout(timer);parent?.removeEventListener('abort',abort);
  if(reader){if(!finished)void reader.cancel().catch(()=>{});try{reader.releaseLock();}catch{/* Canceled read can remain pending. */}}
  else if(response?.body)void response.body.cancel().catch(()=>{});
 }
}
export class AnalyticsApiError extends Error {
 constructor(readonly status:number,readonly code:'invalid_request'|'unavailable'|'integrity_incident'){
  super(code==='integrity_incident'?'Analytics data integrity check failed':'Analytics service unavailable');this.name='AnalyticsApiError';
 }
}
type AnalyticsPage=AnalyticsSnapshot|AnalyticsSnapshotV2;
type AnalyticsAnyRow=AnalyticsRow|AnalyticsRowV2;
type AnalyticsOutcomeRow=Extract<AnalyticsRowV2,{kind:'successful_effects'|'failed_attempt'|'incomplete_evidence'}>;
type AnalyticsFinancialFence=Pick<AnalyticsSnapshot,'binding'|'as_of'|'as_of_unix'>;
export type MarketAnalyticsV2ReadResult=Readonly<{page:AnalyticsSnapshotV2;next:AnalyticsReadCursor|null}>;
export type WalletAnalyticsV2ReadResult=MarketAnalyticsV2ReadResult;
export type MarketAnalyticsReadResult=Readonly<{page:MarketAnalyticsSnapshot;next:AnalyticsReadCursor|null}>;
export type WalletAnalyticsReadResult=Readonly<{page:WalletAnalyticsSnapshot;next:AnalyticsReadCursor|null}>;
type AnalyticsCursorBinding=Readonly<{profile:PublicApiProfile|null;context:string;root:string;snapshot:string;metadata:string;expiresAt:bigint;count:number;seen:ReadonlySet<string>;last:AnalyticsAnyRow|null;receipts:ReadonlyMap<string,string>}>;
type AnalyticsSnapshotBinding=Readonly<{profile:PublicApiProfile|null;root:string;fence:string;shareFence:string;kind:'market'|'wallet';wallet:string|null;protocol:1|2;expiresAt:bigint}>;
const analyticsCursors=new WeakMap<AnalyticsReadCursor,AnalyticsCursorBinding>();
const analyticsSnapshots=new Map<string,AnalyticsSnapshotBinding>();
function analyticsFence(page:AnalyticsPage):string{return canonical({schema_version:page.schema_version,binding:page.binding,as_of:page.as_of,as_of_unix:page.as_of_unix,commitment:page.commitment,expires_at:page.expires_at,...(page.schema_version===2?{coverage:page.coverage}:{})});}
function analyticsMetadata(page:AnalyticsPage):string{return canonical({...page,rows:undefined,next_cursor:undefined});}
function causalTuple(id:Extract<AnalyticsRow,{kind:'activity'|'history'}>['causal_id']):bigint[]{return [id.slot,id.block_ordinal,id.outer_index,id.inner_ordinal].map(BigInt);}
function tupleOrder(left:readonly bigint[],right:readonly bigint[]):number {for(let i=0;i<left.length;i++){if(left[i]!<right[i]!)return -1;if(left[i]!>right[i]!)return 1;}return 0;}
function walletOrder(left:string,right:string):number {
 const encoder=getAddressEncoder(),a=encoder.encode(address(left)),b=encoder.encode(address(right));
 for(let i=0;i<32;i++){if(a[i]!<b[i]!)return -1;if(a[i]!>b[i]!)return 1;}return 0;
}
function isOutcomeRow(row:AnalyticsAnyRow):row is AnalyticsOutcomeRow {return ['successful_effects','failed_attempt','incomplete_evidence'].includes(row.kind);}
function outcomeReceipt(row:AnalyticsOutcomeRow):AnalyticsOutcomeReceipt {return row.kind==='successful_effects'?row.payload.receipt:row.receipt;}
function outcomeTuple(row:AnalyticsOutcomeRow):bigint[]{
 const receipt=outcomeReceipt(row),payload=row.kind==='successful_effects'?row.payload:null;
 const id=payload?.kind==='event'?payload.event.causal_id:null;
 return [BigInt(receipt.slot),BigInt(receipt.block_ordinal),BigInt(id?.outer_index??(payload?.kind==='eventless_opening'?payload.opening.outer_index:'0')),BigInt(id?.inner_ordinal??'0')];
}
function analyticsOrder(a:AnalyticsAnyRow,b:AnalyticsAnyRow,query:AnalyticsContext):number {
 if(isOutcomeRow(a)&&isOutcomeRow(b)){
  const first=outcomeReceipt(a).signature,second=outcomeReceipt(b).signature;
  return -tupleOrder(outcomeTuple(a),outcomeTuple(b))||(first>second?-1:first<second?1:0);
 }
 if(isOutcomeRow(a)||isOutcomeRow(b))throw Error('Analytics row families mixed');
 if(a.kind==='history'&&b.kind==='history')return tupleOrder(causalTuple(a.causal_id),causalTuple(b.causal_id))||Number(a.outcome_id)-Number(b.outcome_id);
 if(a.kind==='activity'&&b.kind==='activity')return -tupleOrder(causalTuple(a.causal_id),causalTuple(b.causal_id));
 if((a.kind==='position'||a.kind==='result')&&(b.kind==='position'||b.kind==='result')){
  let x:bigint|null,y:bigint|null;
  if(query.view==='holders'){
   const outcome=String(query.outcome),left=a.outcomes.find(row=>row.outcome_id===outcome)?.shares_q64??null,right=b.outcomes.find(row=>row.outcome_id===outcome)?.shares_q64??null;
   x=left===null?null:BigInt(left);y=right===null?null:BigInt(right);
  }else if(query.view==='results'&&query.metric==='multiple'){
   x=BigInt(a.result_multiple!.numerator)*BigInt(b.result_multiple!.denominator);y=BigInt(b.result_multiple!.numerator)*BigInt(a.result_multiple!.denominator);
  }else if(query.view==='results'){x=BigInt(a.profit_micro!);y=BigInt(b.profit_micro!);}
  else {x=a.gross_micro===null?null:BigInt(a.gross_micro);y=b.gross_micro===null?null:BigInt(b.gross_micro);}
  if(x===null||y===null){if(x!==y)return x===null?1:-1;}else if(x!==y)return x>y?-1:1;
  if(query.view==='results'){const ap=BigInt(a.profit_micro!),bp=BigInt(b.profit_micro!);if(ap!==bp)return ap>bp?-1:1;}
  return walletOrder(a.wallet,b.wallet)||(a.market_id<b.market_id?-1:a.market_id>b.market_id?1:0);
 }
 return 0;
}
function analyticsRowIdentity(row:AnalyticsAnyRow):string {
 if(isOutcomeRow(row))return row.kind==='successful_effects'?'effect:'+outcomeReceipt(row).signature+':'+outcomeTuple(row).join(':'):'receipt:'+outcomeReceipt(row).signature;
 if(row.kind==='summary')return `summary:${row.wallet}`;
 if(row.kind==='position'||row.kind==='result')return `${row.kind}:${row.market_id}:${row.wallet}`;
 const id=causalTuple(row.causal_id).join(':');return `${row.kind}:${row.market_id}:${id}:${row.kind==='history'?row.outcome_id:''}`;
}
function reasonState(availability:string,reasons:readonly string[]):void {
 if(new Set(reasons).size!==reasons.length||availability==='available'&&reasons.length||availability==='unavailable'&&!reasons.length)throw Error('Analytics availability reason mismatch');
}
function ratio(value:{numerator:string;denominator:string}|null,numerator:string|null,denominator:string|null):void {
 if(value!==null&&(denominator===null||numerator===null||BigInt(value.denominator)===0n||value.numerator!==numerator||value.denominator!==denominator))throw Error('Analytics exact ratio basis mismatch');
}
async function analyticsMarketIdentity(row:{market:string;market_id:string;terms_hash:string},page:AnalyticsFinancialFence,kind:'market'|'wallet',identity:string):Promise<void> {
 canonicalWallet(row.market);
 if(kind==='market'&&(row.market_id!==identity||page.binding.market_id!==identity||page.binding.market!==null&&row.market!==page.binding.market||page.binding.terms_hash!==null&&row.terms_hash!==page.binding.terms_hash))throw Error('Analytics market identity mismatch');
 const program=page.binding.program;if(program!==null){
  const [market]=await getProgramDerivedAddress({programAddress:address(program),seeds:[text.encode('market'),unhex(row.market_id)]});
  if(market!==row.market)throw Error('Analytics market PDA mismatch');
 }
}
async function validateAnalyticsRow(row:AnalyticsRow,page:AnalyticsFinancialFence,kind:'market'|'wallet',identity:string,query:AnalyticsContext):Promise<void> {
 reasonState(row.availability,row.unknown_reasons);
 if(row.kind==='summary'){
  canonicalWallet(row.wallet);if(kind!=='wallet'||query.view!=='summary'||row.wallet!==identity)throw Error('Analytics summary context mismatch');
  const amounts=[row.gross_micro,row.profit_micro,row.roi,row.resolved_count,row.void_refunded_volume_micro];
  if(row.availability==='unavailable'&&amounts.some(value=>value!==null)||row.availability==='available'&&[row.gross_micro,row.profit_micro,row.resolved_count,row.void_refunded_volume_micro].some(value=>value===null))throw Error('Analytics summary money availability mismatch');
  ratio(row.roi,row.profit_micro,row.gross_micro);if(row.availability==='available'&&row.gross_micro!=='0'&&row.roi===null)throw Error('Analytics summary ROI missing');return;
 }
 await analyticsMarketIdentity(row,page,kind,identity);
 if(row.kind==='history'||row.kind==='activity'){
  if(row.block_time!==null)signedTime(row.block_time);if(BigInt(row.causal_id.slot)>BigInt(page.as_of))throw Error('Analytics event beyond snapshot');
  if(row.authority!==null)canonicalWallet(row.authority);
  if(row.kind==='history'){
   if(kind!=='market'||query.view!=='history'||!['MarketCreated','Bought'].includes(row.event_kind)||query.outcome!==null&&row.outcome_id!==String(query.outcome)||!page.binding.outcome_ids.includes(row.outcome_id))throw Error('Analytics history context mismatch');
  }else if(query.view!=='activity'||kind==='wallet'&&(!['Bought','Settled'].includes(row.event_kind)||row.availability==='available'&&row.authority!==identity))throw Error('Analytics activity authority mismatch');
  if(row.availability==='available'&&(row.kind==='history'||row.event_kind==='Bought')&&(row.stored_p_q64===null||BigInt(row.stored_p_q64)===0n))throw Error('Analytics source price basis missing');
  if(row.outcome_id!==null&&kind==='market'&&!page.binding.outcome_ids.includes(row.outcome_id))throw Error('Analytics event outcome mismatch');
  if(row.availability==='unavailable'&&[row.authority,row.gross_micro,row.shares_q64,row.stored_p_q64].some(value=>value!==null))throw Error('Unavailable analytics event exposes amounts');
  if(row.availability==='available'&&row.event_kind==='Bought'&&[row.authority,row.outcome_id,row.gross_micro,row.shares_q64].some(value=>value===null)||(row.gross_micro===null)!==(row.shares_q64===null)||row.gross_micro!==null&&(row.event_kind!=='Bought'||row.authority===null||row.outcome_id===null||BigInt(row.gross_micro)===0n||BigInt(row.shares_q64!)===0n))throw Error('Analytics fill identity incomplete');
  return;
 }
 canonicalWallet(row.wallet);if(kind==='wallet'&&row.wallet!==identity||kind==='market'&&row.kind!==(query.view==='results'?'result':'position')||kind==='wallet'&&!['positions','history'].includes(query.view))throw Error('Analytics position context mismatch');
 if(query.period.startsWith('match:')&&query.period!==`match:${row.source_id}:${row.fixture_id}`)throw Error('Analytics match identity mismatch');
 if(row.terminal_time!==null)signedTime(row.terminal_time);
 const terminal=row.status==='resolved'||row.status==='void';
 if(kind==='wallet'&&query.view==='history'&&(!terminal||query.period==='7d'&&row.terminal_time===null&&row.availability==='available'))throw Error('Analytics completed history context mismatch');
 if(kind==='wallet'&&query.view==='history'&&query.period==='7d'&&row.availability==='available'&&row.terminal_time!==null){
  if(page.as_of_unix===null||BigInt(row.terminal_time)>BigInt(page.as_of_unix)||BigInt(row.terminal_time)<BigInt(page.as_of_unix)-604800n)throw Error('Analytics terminal UTC window mismatch');
 }
 const outcomeIds=row.outcomes.map(outcome=>outcome.outcome_id);
 if(new Set(outcomeIds).size!==outcomeIds.length||outcomeIds.some((id,index)=>id!==String(index))||kind==='market'&&canonical(outcomeIds)!==canonical(page.binding.outcome_ids))throw Error('Analytics position outcome identity mismatch');
 const actual=[row.winnings_micro,row.cashback_micro,row.entitlement_micro,row.profit_micro,row.roi,row.result_multiple,row.refund_micro,row.paid_micro,row.claimable_micro];
 if(row.availability==='unavailable'&&[row.gross_micro,row.buy_count,...actual].some(value=>value!==null)||row.availability==='available'&&(row.gross_micro===null||row.buy_count===null))throw Error('Analytics position money availability mismatch');
 if(!terminal&&actual.some(value=>value!==null))throw Error('Open analytics position exposes terminal money');
 reasonState(row.indicative_availability,row.indicative_unknown_reasons);
 if(row.indicative_availability==='unavailable'&&[row.indicative_curve_value_micro,row.reference_change_num,row.reference_change_den_micro].some(value=>value!==null)||terminal&&row.indicative_availability!=='unavailable')throw Error('Analytics indicative lifecycle mismatch');
 let gross=0n,value=0n,fullGross=true,fullValue=true;
 for(const outcome of row.outcomes){
  reasonState(outcome.availability,outcome.unknown_reasons);
  if(row.availability==='unavailable'&&[outcome.shares_q64,outcome.entry_gross_micro,outcome.average_entry,outcome.current_price_q64,outcome.indicative_curve_value_micro,outcome.reference_change_num,outcome.reference_change_den_micro].some(value=>value!==null))throw Error('Unavailable analytics position exposes outcome amounts');
  if(outcome.availability==='available'&&[outcome.shares_q64,outcome.entry_gross_micro,outcome.current_price_q64,outcome.indicative_curve_value_micro].some(value=>value===null))throw Error('Analytics outcome valuation basis missing');
  if(outcome.price_as_of_unix!==null)signedTime(outcome.price_as_of_unix);
  if(outcome.price_as_of_slot!==null&&BigInt(outcome.price_as_of_slot)>BigInt(page.as_of))throw Error('Analytics price snapshot mismatch');
  if(outcome.entry_gross_micro===null)fullGross=false;else gross+=BigInt(outcome.entry_gross_micro);
  if(outcome.indicative_curve_value_micro===null)fullValue=false;else value+=BigInt(outcome.indicative_curve_value_micro);
  if(outcome.average_entry!==null&&(outcome.shares_q64===null||outcome.entry_gross_micro===null||outcome.average_entry.gross_micro!==outcome.entry_gross_micro||outcome.average_entry.shares_q64!==outcome.shares_q64||BigInt(outcome.shares_q64)===0n||BigInt(outcome.entry_gross_micro)===0n))throw Error('Analytics weighted entry basis mismatch');
  if(outcome.current_price_q64!==null&&(BigInt(outcome.current_price_q64)===0n||outcome.price_as_of_slot===null)||terminal&&outcome.current_price_q64!==null)throw Error('Analytics current price context mismatch');
  if(outcome.availability==='unavailable'&&[outcome.indicative_curve_value_micro,outcome.reference_change_num,outcome.reference_change_den_micro].some(value=>value!==null))throw Error('Unavailable analytics valuation exposes amounts');
  if(outcome.indicative_curve_value_micro!==null){
   if(outcome.shares_q64===null||outcome.current_price_q64===null||outcome.entry_gross_micro===null||terminal)throw Error('Analytics valuation basis missing');
   const expected=BigInt(outcome.shares_q64)*BigInt(outcome.current_price_q64)*1_000_000n/(1n<<128n);
   if(expected>maxU64||outcome.indicative_curve_value_micro!==expected.toString())throw Error('Analytics indicative scale mismatch');
  }
  validateChange(outcome.reference_change_num,outcome.reference_change_den_micro,outcome.indicative_curve_value_micro,outcome.entry_gross_micro);
 }
 if(fullGross&&row.gross_micro!==null&&gross!==BigInt(row.gross_micro))throw Error('Analytics per-outcome gross mismatch');
 if(row.indicative_curve_value_micro!==null&&(!fullValue||value>maxU64||row.indicative_curve_value_micro!==value.toString()))throw Error('Analytics floor sum mismatch');
 validateChange(row.reference_change_num,row.reference_change_den_micro,row.indicative_curve_value_micro,row.gross_micro);
 if(terminal&&row.availability==='available'){
  if([row.winnings_micro,row.cashback_micro,row.entitlement_micro,row.profit_micro,row.refund_micro,row.paid_micro,row.claimable_micro].some(v=>v===null))throw Error('Analytics terminal amount missing');
  if(row.status==='void'){
   if(row.profit_micro!=='0'||row.roi!==null||row.result_multiple!==null||row.refund_micro!==row.gross_micro)throw Error('Analytics VOID victory result refused');
  }else{
   if(BigInt(row.entitlement_micro!)!==BigInt(row.winnings_micro!)+BigInt(row.cashback_micro!)||row.profit_micro!==(BigInt(row.entitlement_micro!)-BigInt(row.gross_micro!)).toString())throw Error('Analytics terminal money basis mismatch');
   ratio(row.roi,row.profit_micro,row.gross_micro);ratio(row.result_multiple,row.entitlement_micro,row.gross_micro);
   if(row.gross_micro!=='0'&&(row.roi===null||row.result_multiple===null))throw Error('Analytics terminal ratio missing');
  }
  if(BigInt(row.paid_micro!)>BigInt(row.entitlement_micro!)||BigInt(row.claimable_micro!)>BigInt(row.entitlement_micro!))throw Error('Analytics paid amount exceeds entitlement');
 }
 if(query.view==='results'&&(row.availability!=='available'||!terminal||query.metric==='multiple'&&(row.status!=='resolved'||row.result_multiple===null||BigInt(row.gross_micro!)<10_000_000n)))throw Error('Analytics result threshold/context mismatch');
}
function validateChange(num:string|null,den:string|null,value:string|null,gross:string|null):void {
 if((num===null)!==(den===null))throw Error('Analytics change ratio incomplete');
 if(num!==null&&(value===null||gross===null||BigInt(den!)===0n||den!==gross||num!==(BigInt(value)-BigInt(gross)).toString()))throw Error('Analytics change ratio basis mismatch');
 if(num===null&&value!==null&&gross!==null&&BigInt(gross)>0n&&BigInt(gross)<=maxU64)throw Error('Analytics change ratio missing');
}
async function readAnalytics(endpoint:ApiEndpoint,kind:'market'|'wallet',identity:string,options:MarketAnalyticsReadOptions|WalletAnalyticsReadOptions,protocol:1|2):Promise<Readonly<{page:AnalyticsPage;next:AnalyticsReadCursor|null}>> {
 const base=resolveApiEndpoint(endpoint),profile=typeof endpoint==='string'?null:endpoint;if(kind==='market'){if(typeof identity!=='string'||!analyticsHex.test(identity))throw Error('Canonical market identity required');}else canonicalWallet(identity);
 const query=analyticsContext(base,kind,identity,options,protocol),clock=options.now??Date.now,current=clockSeconds(clock);
 let cursor:AnalyticsCursorBinding|undefined;
 if(options.cursor!==undefined){
  if(!options.cursor||typeof options.cursor!=='object')throw Error('Unbound analytics cursor');cursor=analyticsCursors.get(options.cursor);
  if(!cursor||cursor.profile!==profile||cursor.context!==query.context||cursor.root!==query.root||current>=cursor.expiresAt||options.snapshot!==undefined&&options.snapshot!==cursor.snapshot)throw Error('Analytics cursor context or expiry refused');
  query.params.set('snapshot',cursor.snapshot);query.params.set('cursor',options.cursor.value);
 }
 const requestedSnapshot=cursor?.snapshot??options.snapshot;
 const knownSnapshot=requestedSnapshot===undefined?undefined:analyticsSnapshots.get(requestedSnapshot);
 if(requestedSnapshot!==undefined&&(!knownSnapshot||knownSnapshot.profile!==profile||knownSnapshot.root!==query.root||current>=knownSnapshot.expiresAt))throw Error('Analytics snapshot context or expiry refused');
 const raw=await analyticsTransport(base,`/v${protocol}/${kind}-analytics/${identity}?${query.params}`,options,protocol,readTimeoutMs(endpoint));
 const page=protocol===1?AnalyticsSnapshotSchema.parse(raw):AnalyticsSnapshotV2Schema.parse(raw);
 if(page.view!==query.view||page.period!==query.period||page.metric!==query.metric||page.outcome!==(query.outcome===null?null:String(query.outcome))||page.rows.length>query.limit||BigInt(page.total_rows)>10000n||BigInt(page.total_rows)<BigInt(page.rows.length)||requestedSnapshot!==undefined&&page.snapshot_id!==requestedSnapshot)throw Error('Analytics page query context mismatch');
 if(page.as_of_unix!==null)signedTime(page.as_of_unix);
 const binding=page.binding;
 for(const key of [binding.genesis,binding.program,binding.wallet,binding.market])if(key!==null)canonicalWallet(key);
 if(binding.program!==null&&binding.program!==FLASHPOINT_MARKET_PROGRAM_ADDRESS||kind==='market'&&(binding.market_id!==identity||binding.wallet!==null)||kind==='wallet'&&(binding.wallet!==identity||[binding.market,binding.market_id,binding.terms_hash].some(v=>v!==null)||binding.outcome_ids.length))throw Error('Analytics root binding mismatch');
 if(new Set(binding.outcome_ids).size!==binding.outcome_ids.length||binding.outcome_ids.some((id,index)=>id!==String(index)))throw Error('Analytics outcome binding mismatch');
 reasonState(page.availability,page.coverage.unknown_reasons);
 const requiresGlobalProof=page.availability==='available'||page.rows.some(row=>row.availability==='available');
 if(page.coverage.as_of!==page.as_of||page.coverage.complete!==!page.coverage.unknown_reasons.length||page.availability==='available'&&!page.coverage.complete||requiresGlobalProof&&(binding.genesis===null||binding.program===null||kind==='market'&&(binding.market===null||binding.terms_hash===null||binding.outcome_ids.length<2)))throw Error('Analytics coverage mismatch');
 let end:bigint|null=null;for(const interval of page.coverage.intervals){const from=BigInt(interval.from),to=BigInt(interval.to);if(from>to||to>BigInt(page.as_of)||end!==null&&from<=end)throw Error('Analytics coverage interval mismatch');end=to;}
 if(page.coverage.census_slot!==null&&BigInt(page.coverage.census_slot)>BigInt(page.as_of))throw Error('Analytics census beyond snapshot');
 if(requiresGlobalProof&&(page.coverage.source!=='committed_snapshot'||page.coverage.origin_admitted!==true||page.coverage.census_slot!==page.as_of||page.coverage.intervals.length!==1||page.coverage.intervals[0]!.from!=='0'||page.coverage.intervals[0]!.to!==page.as_of))throw Error('Analytics conservation coverage incomplete');
 if(query.outcome!==null&&!binding.outcome_ids.includes(String(query.outcome)))throw Error('Analytics requested outcome missing');
 const seen=new Set(cursor?.seen),receipts=new Map(cursor?.receipts);
 for(const row of page.rows){if(isOutcomeRow(row)){
   await validateOutcomeRow(row,page,kind,identity,query);
   const receipt=outcomeReceipt(row),claim=canonical({receipt,execution:row.kind});
   const previous=receipts.get(receipt.signature);if(previous!==undefined&&previous!==claim)throw Error('Analytics conflicting receipt');receipts.set(receipt.signature,claim);
  }else await validateAnalyticsRow(row,page,kind,identity,query);options.signal?.throwIfAborted();const id=analyticsRowIdentity(row);if(seen.has(id))throw Error('Duplicate analytics row');seen.add(id);}
 const expectedKind=query.view==='summary'?'summary':query.view==='activity'?'activity':kind==='market'&&query.view==='history'?'history':query.view==='results'?'result':'position';
 if(page.rows.some(row=>protocol===2&&query.view==='activity'?!isOutcomeRow(row):row.kind!==expectedKind)||query.view==='summary'&&(page.total_rows!=='1'||page.rows.length!==1))throw Error('Analytics view row mismatch');
 if(cursor?.last&&page.rows[0]&&analyticsOrder(cursor.last,page.rows[0],query)>=0)throw Error('Analytics continuation order mismatch');
 for(let i=1;i<page.rows.length;i++)if(analyticsOrder(page.rows[i-1]!,page.rows[i]!,query)>=0)throw Error('Analytics row order mismatch');
 options.signal?.throwIfAborted();const receipt=clockSeconds(clock),expiresAt=BigInt(page.expires_at),fence=analyticsFence(page),metadata=analyticsMetadata(page);
 if(expiresAt<=receipt||expiresAt>receipt+300n)throw Error('Analytics snapshot expiry refused');
 const issuedSnapshot=analyticsSnapshots.get(page.snapshot_id);
 if(issuedSnapshot&&issuedSnapshot.expiresAt>receipt&&(issuedSnapshot.profile!==profile||issuedSnapshot.root!==query.root||issuedSnapshot.fence!==fence))throw Error('Analytics snapshot identity reused');
 if(knownSnapshot&&knownSnapshot.fence!==fence||cursor&&(cursor.snapshot!==page.snapshot_id||cursor.metadata!==metadata))throw Error('Analytics snapshot changed during read');
 const count=(cursor?.count??0)+page.rows.length;if(BigInt(count)>BigInt(page.total_rows)||page.next_cursor===null&&BigInt(count)!==BigInt(page.total_rows)||page.next_cursor!==null&&(page.rows.length!==query.limit||BigInt(count)>=BigInt(page.total_rows)||page.next_cursor===options.cursor?.value))throw Error('Analytics pagination count mismatch');
 for(const [token,entry] of analyticsSnapshots)if(entry.expiresAt<=receipt)analyticsSnapshots.delete(token);
 if(!analyticsSnapshots.has(page.snapshot_id)&&analyticsSnapshots.size>=64)analyticsSnapshots.delete(analyticsSnapshots.keys().next().value!);
 analyticsSnapshots.set(page.snapshot_id,Object.freeze({profile,root:query.root,fence,shareFence:analyticsShareFence(page),kind,wallet:binding.wallet,protocol,expiresAt}));
 let next:AnalyticsReadCursor|null=null;if(page.next_cursor!==null){next=Object.freeze({value:page.next_cursor});analyticsCursors.set(next,{profile,context:query.context,root:query.root,snapshot:page.snapshot_id,metadata,expiresAt,count,seen,receipts,last:page.rows.length?structuredClone(page.rows.at(-1)!):null});}
 return Object.freeze({page,next});
}
export async function readMarketAnalytics(endpoint:ApiEndpoint,marketId:string,options:MarketAnalyticsReadOptions):Promise<MarketAnalyticsReadResult>{const result=await readAnalytics(endpoint,'market',marketId,options,1);if(result.page.schema_version!==1)throw Error('Analytics protocol mismatch');return {page:AnalyticsSnapshotSchema.parse(result.page),next:result.next};}
export async function readWalletAnalytics(endpoint:ApiEndpoint,wallet:string,options:WalletAnalyticsReadOptions):Promise<WalletAnalyticsReadResult>{const result=await readAnalytics(endpoint,'wallet',wallet,options,1);if(result.page.schema_version!==1)throw Error('Analytics protocol mismatch');return {page:AnalyticsSnapshotSchema.parse(result.page),next:result.next};}

export async function readMarketAnalyticsV2(endpoint:ApiEndpoint,marketId:string,options:MarketAnalyticsReadOptions):Promise<MarketAnalyticsV2ReadResult>{
 const result=await readAnalytics(endpoint,'market',marketId,options,2);if(result.page.schema_version!==2)throw Error('Analytics protocol mismatch');return {page:AnalyticsSnapshotV2Schema.parse(result.page),next:result.next};
}
export async function readWalletAnalyticsV2(endpoint:ApiEndpoint,wallet:string,options:WalletAnalyticsReadOptions):Promise<WalletAnalyticsV2ReadResult>{
 const result=await readAnalytics(endpoint,'wallet',wallet,options,2);if(result.page.schema_version!==2)throw Error('Analytics protocol mismatch');return {page:AnalyticsSnapshotV2Schema.parse(result.page),next:result.next};
}
function analyticsShareFence(page:Pick<AnalyticsPage,'as_of'|'as_of_unix'|'commitment'|'expires_at'|'coverage'>):string {
 return canonical({as_of:page.as_of,as_of_unix:page.as_of_unix,commitment:page.commitment,expires_at:page.expires_at,coverage:page.coverage});
}
/** Consult the existing private issuance registry; caller DTOs never mint proof. */
export function assertV2ShareRoot(endpoint:ApiEndpoint,wallet:string,snapshot:string,now:()=>number,metadata?:SocialShareCard['metadata']):void {
 const base=resolveApiEndpoint(endpoint),profile=typeof endpoint==='string'?null:endpoint,current=clockSeconds(now);
 const entry=analyticsSnapshots.get(snapshot),root=canonical({endpoint:base,kind:'wallet',identity:canonicalWallet(wallet),protocol:2,model:2});
 if(!entry||entry.protocol!==2||entry.kind!=='wallet'||entry.wallet!==wallet||entry.profile!==profile||entry.root!==root||current>=entry.expiresAt)throw Error('Issued v2 wallet root required');
 if(metadata&&(metadata.financial_snapshot_id!==snapshot||metadata.wallet!==wallet||analyticsShareFence(metadata)!==entry.shareFence))throw Error('Share financial root changed');
}
function validateOutcomeReceipt(receipt:AnalyticsOutcomeReceipt):void {
 const bytes=getBase58Encoder().encode(receipt.signature);
 if(bytes.length!==64||getBase58Decoder().decode(bytes)!==receipt.signature)throw Error('Analytics receipt signature refused');
 for(const value of [receipt.fee_payer,receipt.block_hash])canonicalWallet(value);
 if(receipt.block_time!==null)signedTime(receipt.block_time);
 if((receipt.network_fee_lamports===null)===(receipt.network_fee_unknown_reason===null))throw Error('Analytics network fee evidence mismatch');
}
async function validateOutcomeMarket(market:string,marketId:string|null,page:AnalyticsFinancialFence,kind:'market'|'wallet',identity:string):Promise<void> {
 canonicalWallet(market);
 if(kind==='market'&&(marketId!==identity||market!==page.binding.market))throw Error('Analytics requested market root mismatch');
 if(marketId!==null){
  const [expected]=await getProgramDerivedAddress({programAddress:FLASHPOINT_MARKET_PROGRAM_ADDRESS,seeds:[text.encode('market'),unhex(marketId)]});
  if(expected!==market)throw Error('Analytics requested market PDA mismatch');
 }
}
async function validateRequestedBuy(buy:AnalyticsRequestedBuy,page:AnalyticsFinancialFence,kind:'market'|'wallet',identity:string):Promise<void> {
 canonicalWallet(buy.buyer);canonicalWallet(buy.position);await validateOutcomeMarket(buy.market,buy.market_id,page,kind,identity);
 if(kind==='wallet'&&buy.buyer!==identity||kind==='market'&&!page.binding.outcome_ids.includes(buy.outcome_id))throw Error('Analytics requested buyer/outcome mismatch');
 const [position]=await getProgramDerivedAddress({programAddress:FLASHPOINT_MARKET_PROGRAM_ADDRESS,seeds:[text.encode('position'),getAddressEncoder().encode(address(buy.market)),getAddressEncoder().encode(address(buy.buyer))]});
 if(position!==buy.position)throw Error('Analytics requested position PDA mismatch');
}
async function validateOpening(opening:AnalyticsOpening,page:AnalyticsFinancialFence,kind:'market'|'wallet',identity:string):Promise<void> {
 for(const value of [opening.requestor,opening.beneficiary,opening.subject])canonicalWallet(value);
 if(kind==='wallet'&&opening.requestor!==identity)throw Error('Analytics opening actor mismatch');
 const seeds:ReadonlyUint8Array[]=[];
 if(opening.opening_type==='referrer_ledger'){
  if(opening.market!==null||opening.market_id!==null||kind==='market')throw Error('Analytics ledger market mismatch');seeds.push(text.encode('ledger'));
 }else{
  if(opening.market===null)throw Error('Analytics opening market missing');
  await validateOutcomeMarket(opening.market,opening.market_id,page,kind,identity);
  seeds.push(text.encode(opening.opening_type==='position'?'position':'ref'),getAddressEncoder().encode(address(opening.market)));
 }
 seeds.push(getAddressEncoder().encode(address(opening.beneficiary)));
 const [subject]=await getProgramDerivedAddress({programAddress:FLASHPOINT_MARKET_PROGRAM_ADDRESS,seeds});
 if(subject!==opening.subject)throw Error('Analytics opening PDA mismatch');
}
async function validateOutcomeRow(row:AnalyticsOutcomeRow,page:AnalyticsFinancialFence,kind:'market'|'wallet',identity:string,query:AnalyticsContext):Promise<void>{
 if(query.view!=='activity'||page.binding.program!==FLASHPOINT_MARKET_PROGRAM_ADDRESS||page.binding.genesis===null)throw Error('Analytics outcome source context mismatch');
 reasonState(row.availability,row.unknown_reasons);const receipt=outcomeReceipt(row);validateOutcomeReceipt(receipt);
 if(row.kind==='successful_effects'){
  if(receipt.finality!=='finalized'||BigInt(receipt.slot)>BigInt(page.as_of))throw Error('Analytics successful effect beyond financial fence');
  const payload=row.payload;
  if(payload.kind==='event'){
   if(payload.event.causal_id.slot!==receipt.slot||payload.event.causal_id.block_ordinal!==receipt.block_ordinal||payload.event.block_time!==receipt.block_time||payload.event.availability!==row.availability||canonical(payload.event.unknown_reasons)!==canonical(row.unknown_reasons))throw Error('Analytics event receipt mismatch');
   await validateAnalyticsRow(payload.event,page,kind,identity,query);
  }else await validateOpening(payload.opening,page,kind,identity);
  return;
 }
 const seen=new Set<string>();
 for(const buy of row.requested_buys){await validateRequestedBuy(buy,page,kind,identity);if(seen.has(buy.outer_index))throw Error('Duplicate analytics requested instruction');seen.add(buy.outer_index);}
 if(row.kind==='failed_attempt'){
  const failure=row.error;
  if(failure.reason==='unknown_transaction_error'?(failure.instruction_index!==null||failure.custom_code!==null):failure.instruction_index===null||(failure.reason==='custom_program_error')!==(failure.custom_code!==null))throw Error('Analytics failure detail mismatch');
  for(const buy of row.requested_buys){
   const expected=failure.instruction_index===null?'unknown':Number(buy.outer_index)<failure.instruction_index?'before_failure':Number(buy.outer_index)===failure.instruction_index?'at_failure':'after_failure';
   if(buy.reached!==expected)throw Error('Analytics requested execution reach mismatch');
  }
 }else{
  if(row.availability!=='unavailable'||!row.unknown_reasons.includes(row.reason)||row.requested_buys.length+row.requested_openings.length===0||row.reason==='insufficient_finality'&&receipt.finality!=='confirmed'||row.reason==='unclosed_prefix'&&(receipt.finality!=='finalized'||BigInt(receipt.slot)<=BigInt(page.as_of)))throw Error('Analytics incomplete evidence mismatch');
  const expectedReach=row.reason==='unknown_observation'?'unknown':'successful';
  if(row.requested_buys.some(buy=>buy.reached!==expectedReach))throw Error('Analytics incomplete requested execution reach mismatch');
  for(const opening of row.requested_openings){await validateOpening(opening,page,kind,identity);if(seen.has(opening.outer_index))throw Error('Duplicate analytics requested instruction');seen.add(opening.outer_index);}
 }
}
