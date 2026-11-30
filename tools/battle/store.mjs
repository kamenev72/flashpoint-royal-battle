// FP-065 step 3b: the Battle CLI's file I/O (key and journal reads, the per-run state file and its
// lock), kept apart from tools/battle/battle.mjs so the lock protocol can be tested directly. Every
// failure is a RunnerRefusal('state', <detail>) with a detail of STATE_DETAILS, or a plain throw for
// the caller to map.
import { randomBytes } from 'node:crypto';
import { closeSync, constants, fstatSync, fsyncSync, linkSync, lstatSync, openSync, readdirSync, readFileSync, readlinkSync, readSync, renameSync, unlinkSync, writeSync } from 'node:fs';
import { join } from 'node:path';
import { RunnerRefusal } from '@flashpoint/client/battle/runner';

export const MAX_STATE = 4 << 20;
/** The closed set of state refusal details (the CLI prints `battle refused: state: <detail>`):
 * why a lock is held, a takeover race lost, a lock lost while saving, or a failed read or write. */
export const STATE_DETAILS = Object.freeze([
  'held by a live process', 'holder not signalable', 'holder unknown', 'unknown boot', 'another pid namespace',
  'taken over meanwhile', 'lock unreadable', 'lock lost', 'lock', 'read', 'write', 'state dir',
]);
const PID_MAX = 0x7fffffff;

/** This process's boot and pid namespace ("<boot id>/<pid ns>"; "none" where /proc has neither).
 * Against a lock of another identity: another boot (both boot ids known) is stale; a side without
 * a boot id cannot be judged against one with it (held, `unknown boot`); this boot with another or
 * no pid namespace cannot be judged by its pid (held, `another pid namespace`). Equal identities
 * ("none/none" on both sides: macOS) are judged by the pid. "Another boot means stale" assumes the
 * state directory is on a local file system of ONE host: a directory shared between hosts (NFS, a
 * synced folder) would let a second host take a live holder's lock over as another boot's. */
export function lockIdentity() {
  let boot = 'none', ns = 'none';
  try { boot = readFileSync('/proc/sys/kernel/random/boot_id', 'utf8').trim(); } catch { /* not Linux */ }
  try { ns = readlinkSync('/proc/self/ns/pid'); } catch { /* not Linux */ }
  return `${boot}/${ns}`.replace(/\s/g, '');
}

/** A plain regular file read without following links, bounded, re-checked after open; throws. */
function readPlainWithId(path, max) {
  let fd = -1;
  try {
    const before = lstatSync(path, { bigint: true });
    if (!before.isFile() || before.size > BigInt(max)) throw new Error('not a plain bounded file');
    fd = openSync(path, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
    const after = fstatSync(fd, { bigint: true });
    if (!after.isFile() || after.dev !== before.dev || after.ino !== before.ino || after.size > BigInt(max)) throw new Error('file changed');
    const buf = Buffer.alloc(Number(after.size));
    let off = 0;
    while (off < buf.length) {
      const n = readSync(fd, buf, off, buf.length - off, off);
      if (n === 0) break;
      off += n;
    }
    if (off !== buf.length) throw new Error('short read');
    return { buf, id: idOf(after) };
  } finally {
    if (fd >= 0) closeSync(fd);
  }
}
export function readPlainOrThrow(path, max) {
  return readPlainWithId(path, max).buf;
}

/** A file's identity: an inode freed a moment ago is often reused by the next new file, so dev/ino
 * alone could pass another writer's file off as ours; size and change time tell them apart. */
const idOf = s => Object.freeze({ dev: s.dev, ino: s.ino, size: s.size, ctimeNs: s.ctimeNs });
const sameId = (a, b) => a === 'absent' || b === 'absent' ? a === b : a.dev === b.dev && a.ino === b.ino && a.size === b.size && a.ctimeNs === b.ctimeNs;
function pathId(path) {
  try { return idOf(lstatSync(path, { bigint: true })); } catch (e) { if (e?.code === 'ENOENT') return 'absent'; throw e; }
}

/** One file per (role, subject, signer), held by one process through a lock file `<state>.lock`
 * in a state directory local to one host (`lockIdentity`)
 * holding "<pid> <nonce> <identity>" (`lockIdentity`). Taking it: write a temp file with our line,
 * then link() it to the lock name (atomic, fails if a lock exists); a lock is never seen half
 * written. A lock is stale only when its holder is surely gone: another boot (`lockIdentity`), or in
 * this boot and pid namespace a pid that does not exist (ESRCH) or is our own, or a malformed line
 * (a pid above 2^31 - 1 included). A live pid, one this user may not signal (EPERM), a kill error of
 * another kind, and a lock of an identity that cannot be judged count as held, each with its detail.
 * A stale lock is renamed away to a unique name (one process wins the rename) and must then be the
 * very file read as stale (dev/ino and its line, whose nonce no other lock has); only then is ours
 * linked in. Anything else that was renamed away is not put back (that could revive a lock another
 * process took over meanwhile): it is removed and the run refuses `taken over meanwhile`; the holder
 * it belonged to stops at its next save. A save checks, after writing its temp file and before the
 * rename, that the lock still holds our line and that the state file is still the one this store
 * last read or wrote (dev, ino, size, change time: a writer that lost the lock and saved since is
 * caught); after the rename it checks the lock again, so a process that lost the lock never sends
 * what it recorded. The window left is the check to the rename (Node has no flock): a holder killed
 * or stalled in it keeps the other's content. Writes are atomic: a temp file with a random suffix,
 * fsync, rename, fsync of the directory. Exit removes only our own lock. Holding the lock, the
 * leftover temp and stale-aside files of this state are removed, each on its own (one another
 * process removed first is skipped, never the end of the cleanup): that disarms a pending temp of a
 * stalled former holder before it can be renamed. A lock that vanishes between our failed take and
 * our read of it (its holder exiting, or a taker renaming it aside) is retried once, then refused
 * `taken over meanwhile`; `lock unreadable` is kept for a lock that exists but is not a plain
 * readable file. */
export function fileStore(dir, name, hooks = {}) {
  const file = join(dir, name), lock = `${file}.lock`;
  // `hooks` are test seams only (the CLI passes none): `identity` stands for this process's.
  const identity = hooks.identity ?? lockIdentity(), mineBoot = identity.split('/')[0];
  const mine = `${process.pid} ${randomBytes(16).toString('hex')} ${identity}`;
  const tmpName = () => `${file}.tmp-${randomBytes(8).toString('hex')}`;
  /** A new file with `text`, fsynced; its descriptor stays open for the caller to close. */
  const writeNewOpen = (path, text) => {
    const fd = openSync(path, constants.O_CREAT | constants.O_EXCL | constants.O_WRONLY | constants.O_NOFOLLOW, 0o600);
    try {
      const data = Buffer.from(text, 'utf8');
      let off = 0;
      while (off < data.length) off += writeSync(fd, data, off, data.length - off);
      fsyncSync(fd);
      return fd;
    } catch (e) {
      closeSync(fd);
      throw e;
    }
  };
  const syncDir = () => { const d = openSync(dir, constants.O_RDONLY); try { fsyncSync(d); } finally { closeSync(d); } };
  /** Link a fully written lock line in; false if a lock exists (or our temp file was removed
   * meanwhile by the cleanup of a process that just took the lock). */
  const take = () => {
    const tmp = tmpName();
    closeSync(writeNewOpen(tmp, mine));
    try { linkSync(tmp, lock); syncDir(); return true; } catch (e) { if (e?.code === 'EEXIST' || e?.code === 'ENOENT') return false; throw e; } finally { try { unlinkSync(tmp); } catch { /* gone */ } }
  };
  /** Null when the holder of a lock line is surely gone, else why it counts as held. */
  const heldBy = text => {
    const [pidText, , theirs] = String(text).split(' ');
    const pid = Number(pidText);
    // Malformed, or a pid no kernel hands out (above 2^31 - 1): stale.
    if (!/^[1-9][0-9]{0,9}$/.test(pidText ?? '') || !Number.isSafeInteger(pid) || pid > PID_MAX) return null;
    if (theirs !== undefined && theirs !== identity) {
      const theirBoot = theirs.split('/')[0];
      if (theirBoot === 'none' || mineBoot === 'none') return 'unknown boot';
      // Another boot: every process of it is gone.
      if (theirBoot !== mineBoot) return null;
      // This boot, another (or no recorded) pid namespace: its pid means nothing here.
      return 'another pid namespace';
    }
    if (pid === process.pid) return null;
    try { process.kill(pid, 0); return 'held by a live process'; } catch (k) {
      if (k?.code === 'ESRCH') return null;
      return k?.code === 'EPERM' ? 'holder not signalable' : 'holder unknown';
    }
  };
  const ours = () => { try { return readPlainOrThrow(lock, 256).toString('utf8') === mine; } catch { return false; } };
  const release = () => { if (ours()) { try { unlinkSync(lock); } catch { /* gone */ } } };
  try {
    let taken = take();
    if (!taken) {
      hooks.afterExists?.();
      let st, text;
      try { st = lstatSync(lock); text = readPlainOrThrow(lock, 256).toString('utf8'); } catch (e) {
        // Gone (or replaced) under us: a race, not a bad lock. Take it once more.
        if (e?.code !== 'ENOENT' && e?.message !== 'file changed') throw new RunnerRefusal('state', 'lock unreadable');
        hooks.beforeRetake?.();
        if (!take()) throw new RunnerRefusal('state', 'taken over meanwhile');
        taken = true;
      }
      if (!taken) {
        const held = heldBy(text);
        if (held !== null) throw new RunnerRefusal('state', held);
        hooks.beforeTakeover?.();
        const aside = `${lock}.stale-${randomBytes(8).toString('hex')}`;
        // Lost the rename: another process took the stale lock over first (no liveness verdict).
        try { renameSync(lock, aside); } catch { throw new RunnerRefusal('state', 'taken over meanwhile'); }
        // The same file: same dev/ino AND the same line (an inode number freed a moment ago is often
        // given to the next new file, so dev/ino alone could pass a fresh lock off as the stale one;
        // a fresh lock's line carries its own random nonce). Gone already: another process took the
        // lock and removed it with its leftovers.
        let got;
        try { got = lstatSync(aside); } catch { throw new RunnerRefusal('state', 'taken over meanwhile'); }
        let gotText = null;
        try { gotText = readPlainOrThrow(aside, 256).toString('utf8'); } catch { /* treated as another lock */ }
        if (got.dev !== st.dev || got.ino !== st.ino || gotText !== text) {
          // Another process replaced the stale lock first. Not put back (a link back could revive a
          // lock a third process has since taken over): removed; its holder stops at its next save.
          try { unlinkSync(aside); } catch { /* gone */ }
          throw new RunnerRefusal('state', 'taken over meanwhile');
        }
        try { unlinkSync(aside); } catch { /* removed by a process that took the lock: take() fails */ }
        if (!take()) throw new RunnerRefusal('state', 'taken over meanwhile');
      }
    }
  } catch (e) {
    if (e instanceof RunnerRefusal) throw e;
    throw new RunnerRefusal('state', 'lock');
  }
  process.once('exit', release);
  // Holding the lock: temp and stale-aside files of this state left by a killed run are ours to
  // remove, each on its own: one another process removed first is skipped, any other failure
  // refuses (a pending temp of a stalled former holder must not survive to be renamed later).
  let leftovers;
  try { leftovers = readdirSync(dir).filter(f => f.startsWith(`${name}.tmp-`) || f.startsWith(`${name}.lock.stale-`)); } catch { release(); throw new RunnerRefusal('state', 'lock'); }
  hooks.beforeCleanup?.(leftovers);
  for (const f of leftovers) {
    try { unlinkSync(join(dir, f)); } catch (e) { if (e?.code !== 'ENOENT') { release(); throw new RunnerRefusal('state', 'lock'); } }
  }
  /** The state file as this store last read or wrote it ('absent': none). */
  let known;
  try { known = pathId(file); } catch { release(); throw new RunnerRefusal('state', 'read'); }
  return {
    release,
    async load() {
      try { lstatSync(file); } catch (e) { if (e?.code === 'ENOENT') { known = 'absent'; return null; } throw new RunnerRefusal('state', 'read'); }
      try {
        const { buf, id } = readPlainWithId(file, MAX_STATE);
        const text = new TextDecoder('utf-8', { fatal: true }).decode(buf);
        known = id;
        return text;
      } catch { throw new RunnerRefusal('state', 'read'); }
    },
    async save(text) {
      if (!ours()) throw new RunnerRefusal('state', 'lock lost');
      const tmp = tmpName();
      const dropTmp = () => { try { unlinkSync(tmp); } catch { /* none */ } };
      let fd;
      try { fd = writeNewOpen(tmp, text); } catch { dropTmp(); throw new RunnerRefusal('state', 'write'); }
      try {
        hooks.beforeRename?.();
        // Still ours, and the file still the one we last read or wrote: else another writer saved
        // since (it took the lock over, or lost it to us and wrote on): never rename over it.
        let now;
        try { now = pathId(file); } catch { dropTmp(); throw new RunnerRefusal('state', 'write'); }
        if (!ours() || !sameId(known, now)) { dropTmp(); throw new RunnerRefusal('state', 'lock lost'); }
        try { renameSync(tmp, file); hooks.renamed?.(); syncDir(); } catch { dropTmp(); throw new RunnerRefusal('state', 'write'); }
        // Our own inode's identity through our descriptor (a rename changes the change time; a path
        // lookup could see a concurrent writer's file instead).
        known = idOf(fstatSync(fd, { bigint: true }));
      } finally {
        closeSync(fd);
      }
      hooks.afterRename?.();
      // Lost during the write: the caller must not go on to send what this save recorded.
      if (!ours()) throw new RunnerRefusal('state', 'lock lost');
    },
  };
}
