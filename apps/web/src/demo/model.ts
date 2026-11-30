import catalogueJson from '../../../../research/fp005/catalog.json';
import scenarioJson from '../../../../research/fp005/scenario-map.json';

type Frozen<T> = T extends readonly unknown[] ? {readonly [K in keyof T]:Frozen<T[K]>}
 : T extends object ? {readonly [K in keyof T]:Frozen<T[K]>} : T;
declare const catalogueBrand:unique symbol;
declare const scenarioBrand:unique symbol;
export type DemoCatalogue = Frozen<typeof catalogueJson> & {readonly [catalogueBrand]:true};
export type CatalogueItem = DemoCatalogue['items'][number];
export type ScenarioModel = Frozen<typeof scenarioJson> & {readonly [scenarioBrand]:true};

const catalogues=new WeakSet<object>(),scenarios=new WeakSet<object>();
const digest=/^[0-9a-f]{64}$/;
function object(value:unknown):Record<string,unknown> {
 if(value===null||typeof value!=='object'||Array.isArray(value)||
  ![Object.prototype,null].includes(Object.getPrototypeOf(value)))throw Error('Expected curated JSON object');
 return value as Record<string,unknown>;
}
function keys(value:Record<string,unknown>,expected:readonly string[]):void {
 if(Object.keys(value).sort().join(',')!==[...expected].sort().join(','))throw Error('Unknown or missing curated field');
}
function canonical(value:unknown):string {
 if(Array.isArray(value))return '['+value.map(canonical).join(',')+']';
 if(value!==null&&typeof value==='object')return '{'+Object.entries(object(value)).sort(([a],[b])=>a<b?-1:a>b?1:0).map(([k,v])=>JSON.stringify(k)+':'+canonical(v)).join(',')+'}';
 if(value===null||typeof value==='string'||typeof value==='boolean'||typeof value==='number'&&Number.isFinite(value))return JSON.stringify(value);
 throw Error('Expected curated JSON value');
}
function freeze<T>(value:T):Frozen<T> {
 if(value!==null&&typeof value==='object'){Object.values(value).forEach(freeze);Object.freeze(value);}
 return value as Frozen<T>;
}
// These are the existing admitted research inputs, not a second price model.
const admittedItems=new Map(catalogueJson.items.map(item=>[item.match_id,canonical(item)]));
const admittedScenario=canonical(scenarioJson);

/** Capture only already admitted catalogue entries; new sources need admission. */
export function captureCatalogue(input:unknown):DemoCatalogue {
 const root=object(input);keys(root,['schema','items']);
 if(root.schema!==catalogueJson.schema||!Array.isArray(root.items)||root.items.length===0||root.items.length>catalogueJson.items.length)throw Error('Unadmitted catalogue');
 const seen=new Set<string>();
 for(const raw of root.items){
  const item=object(raw);keys(item,['match_id','date','sides','manifest','sha256']);
  if(typeof item.match_id!=='string'||!/^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(item.match_id)||item.match_id.length>100||seen.has(item.match_id))throw Error('Invalid or duplicate match ID');
  seen.add(item.match_id);
  if(typeof item.date!=='string'||!/^20[0-9]{2}-[0-9]{2}-[0-9]{2}$/.test(item.date)||item.date<'2026-01-01'||
   new Date(item.date+'T00:00:00.000Z').toISOString().slice(0,10)!==item.date)throw Error('Invalid reconstruction date');
  if(typeof item.sha256!=='string'||!digest.test(item.sha256)||canonical(item)!==admittedItems.get(item.match_id))throw Error('Unadmitted match or manifest digest');
 }
 const captured=freeze(structuredClone(input)) as DemoCatalogue;catalogues.add(captured);return captured;
}

/** Only a direct user click may follow this public, credential-free source. */
function outboundSource(value:unknown):void {
 if(typeof value!=='string'||value.length>2048)throw Error('Invalid external source');
 const url=new URL(value);
 if(url.protocol!=='https:'||url.hostname!=='polymarket.com'||url.port||url.username||url.password||url.search||url.hash||
  !url.pathname.startsWith('/sports/')||url.href!==value)throw Error('Unsafe external source');
}
/** Capture the frozen CP3 model exactly; unknown fields never become execution facts. */
export function captureScenarioMap(input:unknown):ScenarioModel {
 const root=object(input),external=object(root.external);
 outboundSource(external.source_url);
 if(canonical(input)!==admittedScenario)throw Error('Unadmitted scenario model');
 const captured=freeze(structuredClone(input)) as ScenarioModel;scenarios.add(captured);return captured;
}
export function isCapturedCatalogue(value:unknown):value is DemoCatalogue {
 return value!==null&&typeof value==='object'&&catalogues.has(value);
}
export function isCapturedScenario(value:unknown):value is ScenarioModel {
 return value!==null&&typeof value==='object'&&scenarios.has(value);
}
const catalogue=captureCatalogue(catalogueJson),scenario=captureScenarioMap(scenarioJson);
if(!catalogue.items.some(item=>item.match_id===scenario.bindings.match_id&&item.sha256===scenario.bindings.manifest_sha256))throw Error('Scenario catalogue binding mismatch');
export const capturedDemoModel=Object.freeze({catalogue,scenario});
