import catalog from '../../../../research/fp005/catalog.json';
import type {ImmutableTerms,NativeTermsInput} from '@flashpoint/client';
export type MatchSource=Readonly<{source_id:number;fixture_id:string}>;
export type TeamFlag='EnglandFlag'|'ArgentinaFlag'|'NeutralFlag';
export type MatchTeams=Readonly<{names:readonly string[];flags:readonly TeamFlag[];publicReplay:boolean;date:string|null;caption:string}>;
/** Catalog cardinality is part of the public reconstruction identity. */
export function isPublicReconstruction(source:MatchSource,sourceCatalog:Readonly<{items:readonly unknown[]}>=catalog):boolean {
 return source.source_id===7&&BigInt(source.fixture_id)>=(1n<<63n)&&sourceCatalog.items.length===1;
}
export function matchTeams(source:MatchSource):MatchTeams {
 const publicReplay=isPublicReconstruction(source);
 return Object.freeze({names:Object.freeze(publicReplay?[...catalog.items[0]!.sides]:['Team 1','Team 2']),flags:Object.freeze<TeamFlag[]>(publicReplay?['EnglandFlag','ArgentinaFlag']:['NeutralFlag','NeutralFlag']),publicReplay,date:publicReplay?catalog.items[0]!.date:null,caption:publicReplay?'Replay of a real 2026 match':'Local test data'});
}
export type MarketDisplay=Readonly<{question:string;outcomes:readonly Readonly<{index:number;label:string}>[];verified:boolean}>;
const awaiting:MarketDisplay=Object.freeze({question:'Awaiting verification',outcomes:Object.freeze([]),verified:false});
/** Display binding only. Input must be the captured immutable row verified by SDK
 * verifyNativeTerms, and verified its result. Identity equality does not verify
 * arbitrary mutated terms. Canonical terms and review snapshots stay untouched. */
export function marketDisplay(input:NativeTermsInput,verified:ImmutableTerms|null|undefined):MarketDisplay {
 if(!verified||input.market_id!==verified.marketId||input.terms_hash!==verified.termsHash)return awaiting;
 const q=input.original_terms.question,teams=matchTeams(input.original_terms);
 const next=q.predicate===1;
 // MODEL product extension (FP-039 MVP-DEMO): the kickoff-anchored 3-outcome market (opening_seq 0) is the whole-match winner.
 const winner=next&&String(input.original_terms.opening_seq)==='0';
 // MODEL product extension (operator 2026-10-14 round 2): "Who takes the lead? · before FT". Discriminator: a period-2
 // next-goal row opened in the first half (opening_clock_ms < 45′, opening_seq > 0) at a level non-zero birth score.
 // The keeper only births current-period questions, so a protocol row never has this shape (fixture key lead-ft).
 const [b1,b2]=input.original_terms.observed_birth_score;
 const lead=next&&!winner&&q.period===2&&BigInt(input.original_terms.opening_clock_ms)<2700000n&&b1===b2&&b1>0;
 const question=winner?'Who wins? · Full match':lead?'Who takes the lead? · before FT':next?`Who scores next? · ${q.period===1?'1st':'2nd'} half`:`Will ${teams.names[q.side-1]} equalize before ${q.period===1?'half-time':'full-time'}?`;
 const labels=winner?[...teams.names,'Draw']:lead?[...teams.names,'Nobody']:next?[...teams.names,'No goal']:['Yes','No'];
 return Object.freeze({question,outcomes:Object.freeze(labels.map((label,index)=>Object.freeze({index,label}))),verified:true});
}
