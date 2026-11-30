/** Shared actual App fixture; REST snapshots and claim cards are simulated. */
import {mount as mountApp} from './fp020-social';
export const mount=()=>mountApp({rest:true});
