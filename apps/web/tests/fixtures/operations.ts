import { reserveJournal, commitJournalSigned, transitionJournal, type JournalRecord } from '@flashpoint/client';

/** Synthetic journal metadata only; no signed transaction or public signature. */
export function operationFixture(progress: 'reserved'|'signed'|'RPCaccepted'|'processed'|'confirmed'|'finalized'|'failed' = 'confirmed', unknown = false): JournalRecord {
  let record = reserveJournal({id:'synthetic-operation',scope:'synthetic-scope',payer:'11111111111111111111111111111111',genesisHash:'11111111111111111111111111111111',reviewFingerprint:'a'.repeat(64),messageSha256:'b'.repeat(64)}, []);
  if (progress !== 'reserved') {
    record = commitJournalSigned(record, record.revision, JSON.stringify({synthetic:true}), 'c'.repeat(64));
    if (progress !== 'signed') record = transitionJournal(record, record.revision, progress, progress === 'RPCaccepted' ? null : {commitment:progress === 'failed' ? 'finalized' : progress,slot:'42',error:progress === 'failed' ? 'synthetic execution failure' : progress === 'processed' || progress === 'confirmed' ? 'provisional execution error' : null});
  }
  return unknown ? transitionJournal(record,record.revision,'UNKNOWN') : record;
}
