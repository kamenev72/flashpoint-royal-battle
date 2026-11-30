import {
 commitJournalSigned, journalSnapshot, reserveJournalAdmission, transitionJournal, validateJournalRecord,
 type JournalPort, type JournalRecord,
} from '@flashpoint/client';

const storeName = 'operations';
export type IndexedDbJournal = JournalPort & {close(): void};
/** Same-origin tabs share one transaction owner; there is no volatile fallback. */
export async function createIndexedDbJournal(options: {name?: string; factory?: IDBFactory} = {}): Promise<IndexedDbJournal> {
 const factory = options.factory ?? globalThis.indexedDB;
 if (!factory) throw new Error('IndexedDB unavailable');
 const db = await new Promise<IDBDatabase>((resolve, reject) => {
  let refused = false;
  const request = factory.open(options.name ?? 'flashpoint-journal', 1);
  const fail = (error: unknown) => {refused = true; reject(error);};
  request.onblocked = () => fail(new Error('IndexedDB open blocked'));
  request.onerror = () => fail(request.error ?? new Error('IndexedDB open failed'));
  request.onupgradeneeded = () => {
   try {
    if (refused) {request.transaction?.abort(); return;}
    if (!request.result.objectStoreNames.contains(storeName)) request.result.createObjectStore(storeName, {keyPath: 'id'});
   } catch (error) {fail(error); request.transaction?.abort();}
  };
  request.onsuccess = () => {
   if (refused) {request.result.close(); return;}
   if (!request.result.objectStoreNames.contains(storeName)) {
    request.result.close(); fail(new Error('IndexedDB journal schema missing')); return;
   }
   resolve(request.result);
  };
 });
 let closed = false;
 const close = () => {closed = true; db.close();};
 db.onversionchange = close;
 function run<T>(mode: IDBTransactionMode, work: (store: IDBObjectStore, done: (value: T) => void, fail: (error: unknown) => void) => void): Promise<T> {
  return new Promise((resolve, reject) => {
   if (closed) {reject(new Error('IndexedDB journal closed')); return;}
   let tx: IDBTransaction;
   try {tx = db.transaction(storeName, mode, mode === 'readwrite' ? {durability: 'strict'} : undefined);} catch (error) {reject(error); return;}
   let value: T;
   let ready = false;
   let failed = false;
   const fail = (error: unknown) => {
    if (failed) return;
    failed = true; reject(error);
    try {tx.abort();} catch { /* Transaction may already have aborted. */ }
   };
   tx.onabort = () => fail(tx.error ?? new Error('IndexedDB transaction aborted'));
   tx.onerror = () => fail(tx.error ?? new Error('IndexedDB transaction failed'));
   tx.oncomplete = () => {
    if (failed) return;
    if (!ready) {fail(new Error('IndexedDB transaction completed without result')); return;}
    resolve(value);
   };
   if (mode === 'readwrite' && tx.durability !== 'strict') {fail(new Error('IndexedDB strict durability unavailable')); return;}
   try {work(tx.objectStore(storeName), result => {value = result; ready = true;}, fail);} catch (error) {fail(error);}
  });
 }
 function read<T>(request: IDBRequest<T>, success: (value: T) => void, fail: (error: unknown) => void): void {
  request.onerror = () => fail(request.error ?? new Error('IndexedDB request failed'));
  request.onsuccess = () => {try {success(request.result);} catch (error) {fail(error);}};
 }
 function update(id: string, operation: (record: JournalRecord) => JournalRecord): Promise<JournalRecord> {
  return run('readwrite', (store, done, fail) => {
   read(store.get(id), row => {
    const next = operation(validateJournalRecord(row));
    read(store.put(next), () => done(journalSnapshot(next)), fail);
   }, fail);
  });
 }
 return {
  close,
  reserve(identity) {
   return run('readwrite', (store, done, fail) => {
    read(store.getAll(), rows => {
     const admission = reserveJournalAdmission(identity, rows.map(validateJournalRecord));
     read(store.put(admission.record), () => done(admission), fail);
    }, fail);
   });
  },
  get(id) {
   return run('readonly', (store, done, fail) => {
    read(store.get(id), row => done(row === undefined ? null : journalSnapshot(validateJournalRecord(row))), fail);
   });
  },
  list(filter = {}) {
   return run('readonly', (store, done, fail) => {
    read(store.getAll(), rows => {
     const records = rows.map(validateJournalRecord);
     done(Object.freeze(records.filter(row => (filter.scope === undefined || row.scope === filter.scope) && (filter.payer === undefined || row.payer === filter.payer)).map(journalSnapshot)));
    }, fail);
   });
  },
  commitSigned: (id, revision, packet, digest) => update(id, row => commitJournalSigned(row, revision, packet, digest)),
  transition: (id, revision, state, status) => update(id, row => transitionJournal(row, revision, state, status)),
 };
}
