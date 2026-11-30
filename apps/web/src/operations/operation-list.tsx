import {copy} from '../copy';
import React, { useRef, useState } from 'react';
import { validateJournalRecord, type JournalRecord } from '@flashpoint/client';

export type OperationListProps = {
  records: readonly JournalRecord[];
  onTrack: (id: string) => Promise<void>;
  errors?: Readonly<Record<string, string>>;
};

/** Journal progress is a transaction observation, never proof of a payout. */
export function operationLabel(record: JournalRecord): string {
  if (record.state === 'UNKNOWN') return copy.statusUnknown;
  if (record.state === 'reserved') return copy.waitingForWallet;
  if (record.state === 'signed' || record.state === 'RPCaccepted') return copy.sending;
  if (record.state === 'processed' || record.state === 'confirmed') return copy.confirming;
  return record.state === 'finalized' ? copy.confirmed : copy.failed;
}

function OperationRow({ record, onTrack, error }: {record: JournalRecord; onTrack: OperationListProps['onTrack']; error?: string}) {
  const pending = useRef(false);
  const [checking, setChecking] = useState(false);
  const [trackingError, setTrackingError] = useState<string | null>(null);
  async function track() {
    if (pending.current) return;
    pending.current = true;
    setChecking(true);
    setTrackingError(null);
    try {
      await onTrack(record.id);
    } catch (failure) {
      setTrackingError(failure instanceof Error ? failure.message : copy.statusCheckFailed);
    } finally {
      pending.current = false;
      setChecking(false);
    }
  }
  const terminal = record.state === 'finalized' || record.state === 'failed';
  return <li>
    <h3>{operationLabel(record)}</h3>
    {(record.state === 'processed' || record.state === 'confirmed') && <p>{copy.awaitingFinalConfirmation}</p>}
    {record.state === 'failed' && <p role="alert">{copy.transactionFailed}</p>}
    {record.state !== 'failed' && record.status?.error && <p role="alert">{copy.transactionCheckProblem}</p>}
    {(error || trackingError) && <p role="alert">{copy.checkStatusError}</p>}
    <details><summary>{copy.transactionDetails}</summary>
    <p>{copy.operation} {record.id}</p>
    <dl>
      <dt>{copy.state}</dt><dd aria-label={copy.state}>{record.state}</dd>
      <dt>{copy.strongestProgress}</dt><dd aria-label={copy.progress}>{record.progress}</dd>
      <dt>{copy.commitment}</dt><dd aria-label="Commitment">{record.status?.commitment ?? copy.notObserved}</dd>
      {record.status && <><dt>{copy.observationSlot}</dt><dd>{record.status.slot}</dd></>}
    </dl>
    {record.state === 'UNKNOWN' && <p>{copy.unknownOperation}</p>}
    {record.progress === 'reserved' && <p>{copy.reservedOperation}</p>}
    {record.status?.error && <p>{record.status.commitment === 'finalized' ? copy.executionError : copy.preliminaryError}: {record.status.error}</p>}
    {record.status && <p>{copy.rpcObservation} {record.status.commitment}{copy.statusTrust}</p>}
    {terminal && <p>{copy.economicVerification}</p>}
    {error && <p>{error}</p>}
    {trackingError && <p>{trackingError}</p>}
    </details>
    {!terminal && <button type="button" disabled={checking} aria-busy={checking} onClick={()=>{void track();}}>{copy.checkStatus}</button>}
    {checking && <p role="status">{copy.checkingStatus}</p>}
  </li>;
}

export function OperationList({records, onTrack, errors}: OperationListProps) {
  const validated = records.map(record => validateJournalRecord(record));
  return <section className="operation-section" aria-label={copy.operations}>
    <h2>{copy.operations}</h2>
    {validated.length === 0 ? <p>{copy.noOperations}</p> : <ul>{validated.map(record=><OperationRow key={record.id} record={record} onTrack={onTrack} error={errors?.[record.id]}/>)}</ul>}
  </section>;
}

export default OperationList;
