import {capturedDemoModel,isCapturedCatalogue,type CatalogueItem,type DemoCatalogue} from './model';

export type MatchPickerProps = Readonly<{
 catalogue?:DemoCatalogue;selectedPreview:string|null;onPreview:(item:CatalogueItem)=>void;
}>;

/** Preview has no market, signing, lifecycle or journal capability. */
export function MatchPicker({catalogue=capturedDemoModel.catalogue,selectedPreview,onPreview}:MatchPickerProps) {
 if(!isCapturedCatalogue(catalogue))return <p className="data-state" role="alert">Reconstruction catalogue unavailable.</p>;
 const selected=catalogue.items.find(item=>item.match_id===selectedPreview);
 return <section className="market-context demo-match-picker" aria-label="Match preview">
  <h2>Choose a reconstruction</h2>
  <p className="ticket-intro">Preview only. Your current market, purchase review and saved operations stay with their original terms.</p>
  <label>Reconstruction preview
   <select value={selected?.match_id??''} onChange={event=>{
    const item=catalogue.items.find(row=>row.match_id===event.target.value);if(item)onPreview(item);
   }}>
    <option value="">Choose a match</option>
    {catalogue.items.map(item=><option key={item.match_id} value={item.match_id}>{item.sides.join(' vs ')} · {item.date}</option>)}
   </select>
  </label>
  {selected?<><p className="ticket-hint">Reconstruction · source {capturedDemoModel.scenario.fp.source} · model timing</p>
   <dl className="market-provenance"><dt>Match date</dt><dd>{selected.date}</dd><dt>Manifest digest</dt><dd>{selected.sha256}</dd></dl></>
   :selectedPreview!==null?<p className="data-state" role="status">Selected preview unavailable in the admitted catalogue.</p>:null}
 </section>;
}
