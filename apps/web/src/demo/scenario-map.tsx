import type {NativeTermsInput} from '@flashpoint/client';
import {capturedDemoModel,isCapturedScenario,type ScenarioModel} from './model';

export type ScenarioMapProps = Readonly<{
 /** Existing SDK-verified immutable terms; display never grants money admission. */
 currentMarket:NativeTermsInput|null;model?:ScenarioModel;
}>;
function matchesCurrent(model:ScenarioModel,market:NativeTermsInput):boolean {
 const fp=model.fp,t=market.original_terms,q=t.question;
 return /^[0-9a-f]{64}$/.test(market.market_id)&&/^[0-9a-f]{64}$/.test(market.terms_hash)&&
  market.question_key===fp.question_key&&t.source_id===fp.source&&t.fixture_id===fp.fixture&&
  t.schema_version===1&&t.rule_version===1&&t.local_finality_policy_version===1&&
  t.template_id===1&&t.template_version===1&&t.k===2&&t.outcome_order.join(',')==='0,1,255'&&
  q.version===1&&q.predicate===0&&q.cutoff===0&&q.side===fp.side&&q.period===fp.period&&
  t.opening_seq===fp.opening_seq&&t.original_action_id===fp.original_action_id&&t.opening_clock_ms===fp.opening_clock_ms&&
  t.observed_birth_score.join(',')===fp.opening_score.join(',');
}
const readable=(id:string)=>id.replaceAll('_',' ');

/** Explanatory CP3 model only. No quote arithmetic, network or money actions. */
export function ScenarioMap({currentMarket,model=capturedDemoModel.scenario}:ScenarioMapProps) {
 if(!isCapturedScenario(model))return <p className="data-state" role="alert">Scenario map unavailable: model admission required.</p>;
 const fp=model.fp,external=model.external;
 const binding=currentMarket===null?'Current immutable market unavailable. Model context only.':
  matchesCurrent(model,currentMarket)?'Model fields match the current immutable market. Execution is checked by the purchase owner.':
  'Model source, fixture or immutable terms differs from the current market. These paths do not cover that market.';
 return <section className="market-context demo-scenario-map" aria-label="Scenario map">
  <h2>How the match can unfold</h2>
  <p className="ticket-intro">Model · n={model.n}</p>
  <p>Four normal paths explain two different questions. No combined actual PnL, guaranteed profit or referral income is established.</p>
  <p className="data-state" role="status" aria-label="Model binding">{binding}</p>
  {currentMarket&&<dl className="market-provenance"><dt>Current market</dt><dd>{currentMarket.market_id}</dd><dt>Current immutable terms</dt><dd>{currentMarket.terms_hash}</dd></dl>}
  <h3>Flashpoint model question</h3><p>{fp.predicate}</p>
  <dl className="market-provenance">
   <dt>Half / participant</dt><dd>{fp.period} / {fp.side}</dd><dt>Opening score</dt><dd>{fp.opening_score.join(' : ')}</dd>
   <dt>Model source / fixture</dt><dd>{fp.source} / {fp.fixture}</dd><dt>Question key</dt><dd>{fp.question_key}</dd>
   <dt>Opening sequence / action</dt><dd>{fp.opening_seq} / {fp.original_action_id}</dd><dt>Opening model clock</dt><dd>{fp.opening_clock_ms} ms</dd>
   <dt>Currency</dt><dd>{fp.currency}</dd><dt>Revision</dt><dd>{fp.revision}</dd><dt>Settlement</dt><dd>{fp.settlement}</dd>
   <dt>No winning shares</dt><dd>{fp.winner_no_shares}</dd><dt>Cashback</dt><dd>{fp.cashback}</dd>
  </dl>
  <table className="scenario-paths"><caption>Four model paths</caption><thead><tr>
   <th scope="col">Match path</th><th scope="col">Scores after opening</th><th scope="col">Flashpoint equalizer</th><th scope="col">External England win</th>
  </tr></thead><tbody>{model.normal_paths.map(path=><tr key={path.id}>
   <th scope="row">{readable(path.id)}</th><td>{path.score_path.length?path.score_path.map(score=>score.join(' : ')).join(' → '):`${fp.opening_score.join(' : ')} held`}</td>
   <td>{path.F}</td><td>{path.E}</td>
  </tr>)}</tbody></table>
  <section className="external-context" aria-label="External context">
   <h3>External context · Polymarket</h3><p>{external.condition}</p>
   <dl className="market-provenance">
    <dt>Executable quote</dt><dd>{external.executable_price}</dd><dt>Depth</dt><dd>{external.depth}</dd><dt>Fill</dt><dd>{external.fill}</dd>
    <dt>Currency / FX</dt><dd>{external.currency}</dd><dt>Size</dt><dd>{external.size}</dd><dt>Quote as of</dt><dd>{external.quote_asof}</dd>
    <dt>Rules accessed</dt><dd>{external.accessed}</dd><dt>Settlement period</dt><dd>{external.settlement_period}</dd><dt>Stated payout rule</dt><dd>{external.fixed_payout}</dd>
    <dt>Cancellation</dt><dd>{external.cancellation}</dd><dt>Postponement</dt><dd>{external.postponement}</dd>
    <dt>Revision</dt><dd>{external.revision}</dd><dt>Source policy</dt><dd>{external.source_policy}</dd>
   </dl>
   <p className="data-state" role="status" aria-label="Cross-market coverage">Cross-market financial coverage unavailable: external quote, size, time, depth, fill and currency / FX are UNKNOWN.</p>
   <a href={external.source_url} rel="noopener noreferrer" referrerPolicy="no-referrer">Open Polymarket source</a>
   <p className="ticket-hint">External rules source only. Following the link is your choice; no external order is placed here.</p>
  </section>
  <details className="market-details"><summary>Limits and broken paths ({model.broken_branches.length})</summary>
   <ul>{model.broken_branches.map(branch=><li key={branch.id}><strong>{readable(branch.id)}</strong><p>{branch.implication}</p></li>)}</ul>
  </details>
  <details className="market-details"><summary>Model provenance and rejected pair</summary>
   <dl className="market-provenance"><dt>Match / manifest digest</dt><dd>{model.bindings.match_id} / {model.bindings.manifest_sha256}</dd>
    <dt>FP research extraction digest</dt><dd>{model.bindings.fp_terms_sha256}</dd><dt>External rules extraction digest</dt><dd>{model.bindings.external_rules_sha256}</dd>
    <dt>Rejected external / FP pair</dt><dd>{model.rejected_pair.E} / {model.rejected_pair.F}</dd>
   </dl><p>The rejected pair can both answer NO at {model.rejected_pair.final_score.join(' : ')}. Extraction digests are research provenance, not a current chain receipt.</p>
  </details>
 </section>;
}
