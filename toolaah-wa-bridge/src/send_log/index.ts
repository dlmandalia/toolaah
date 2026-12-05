/**
 * M31 two-phase booking send log (U2.49; 04-lld/08-delta-v042-budgets.md §2-§4, api §4).
 * Exports the `SendLog` that CR-031 (`outbox_send/booking_send_hook.ts`) drives.
 *
 * On-disk encoding: `<data_dir>/send_log/booking.jsonl`, UTF-8, one JSON object per line
 * ending in "\n": {"idem_key","att","phase","caller_id"?,"wa_msg_id"?,"at"}. No payload,
 * text or credential is ever written. ATTEMPTING and ACCEPTED are appended then
 * fdatasynced before they resolve; CONFIRMED is appended with no fsync.
 * A failed write or fsync truncates the file back to its length before the call.
 * On open: a leftover `booking.jsonl.tmp` is deleted, a torn last line (no trailing "\n")
 * is truncated away, and every complete line must parse or the open fails `Corrupt`.
 * The latest record per key wins. Nothing is thrown out of a `SendLog` method.
 */
import * as nodeFs from 'node:fs/promises';
import { join } from 'node:path';
import type { Clock } from '../clock.ts';

export type SendLogPhase = 'ATTEMPTING' | 'ACCEPTED' | 'CONFIRMED';
export type SendLogError = 'FsyncFailed' | 'Corrupt' | 'Full';
export type Result<T, E> = { ok: true; value: T } | { ok: false; error: E };
export interface SendLog {
  attempting(rec: { idem_key: string; att: number; caller_id?: string }): Promise<Result<void, SendLogError>>;
  accepted(rec: { idem_key: string; att: number; wa_msg_id: string }): Promise<Result<void, SendLogError>>;
  confirmed(rec: { idem_key: string; att: number }): Promise<Result<void, SendLogError>>;
  replayOpen(): Promise<Array<{ idem_key: string; att: number; phase: 'ATTEMPTING' | 'ACCEPTED'; wa_msg_id?: string }>>;
}

/** What a re-fetched `booking_post` item does: send it, or skip GOWA and run the restart action. */
export type RefetchDecision =
  | { action: 'send' }
  | { action: 'skip'; restart: 'unknown' | 'ack' | 'none'; att: number; wa_msg_id?: string };

export interface BookingSendLog extends SendLog {
  /** `skip` when the log holds this `idem_key` at `att` or higher, whatever its phase. */
  refetchDecision(item: { idem_key: string; att: number }): RefetchDecision;
}

/** The file handle calls the log makes. */
export interface SendLogHandle {
  write(data: Uint8Array): Promise<unknown>;
  datasync(): Promise<void>;
  sync(): Promise<void>;
  close(): Promise<void>;
}

/** The fs calls the log makes; injectable so tests can record the order or fail a write or fsync. */
export interface SendLogFs {
  mkdir(path: string, opts: { recursive: true }): Promise<unknown>;
  open(path: string, flags: string): Promise<SendLogHandle>;
  readFile(path: string): Promise<Uint8Array>;
  truncate(path: string, len: number): Promise<void>;
  rename(from: string, to: string): Promise<void>;
  rm(path: string, opts: { force: true }): Promise<void>;
}

/** The file is rewritten to its open keys at this size (10 MiB). */
export const ROTATE_BYTES = 10 * 1024 * 1024;
/** Most keys the in-memory index holds; the oldest CONFIRMED entry makes room. */
export const INDEX_CAP = 1000;

const LOG_DIR = 'send_log';
const LOG_FILE = 'booking.jsonl';
const TMP_FILE = 'booking.jsonl.tmp';

type LogRecord = {
  idem_key: string;
  att: number;
  phase: SendLogPhase;
  caller_id?: string;
  wa_msg_id?: string;
  at: string;
};

const PHASES: ReadonlySet<string> = new Set<SendLogPhase>(['ATTEMPTING', 'ACCEPTED', 'CONFIRMED']);
const KEYS: ReadonlySet<string> = new Set(['idem_key', 'att', 'phase', 'caller_id', 'wa_msg_id', 'at']);
const OK: Result<void, SendLogError> = { ok: true, value: undefined };

const fail = <T>(error: SendLogError): Result<T, SendLogError> => ({ ok: false, error });
const isOpen = (p: SendLogPhase): p is 'ATTEMPTING' | 'ACCEPTED' => p !== 'CONFIRMED';

function encode(r: LogRecord): string {
  return (
    JSON.stringify({
      idem_key: r.idem_key,
      att: r.att,
      phase: r.phase,
      ...(r.caller_id === undefined ? {} : { caller_id: r.caller_id }),
      ...(r.wa_msg_id === undefined ? {} : { wa_msg_id: r.wa_msg_id }),
      at: r.at,
    }) + '\n'
  );
}

/** One complete line as a record, or null when it does not parse or has the wrong shape. */
function decode(line: string): LogRecord | null {
  let v: unknown;
  try {
    v = JSON.parse(line);
  } catch {
    return null;
  }
  if (typeof v !== 'object' || v === null || Array.isArray(v)) return null;
  const o = v as Record<string, unknown>;
  if (Object.keys(o).some((k) => !KEYS.has(k))) return null;
  if (typeof o.idem_key !== 'string' || o.idem_key.length === 0) return null;
  if (typeof o.att !== 'number' || !Number.isSafeInteger(o.att) || o.att < 0) return null;
  if (typeof o.phase !== 'string' || !PHASES.has(o.phase)) return null;
  if (typeof o.at !== 'string') return null;
  if (o.caller_id !== undefined && typeof o.caller_id !== 'string') return null;
  if (o.phase === 'ACCEPTED' ? typeof o.wa_msg_id !== 'string' : o.wa_msg_id !== undefined) return null;
  return o as unknown as LogRecord;
}

/** Latest record per key, in last-update order; null when a complete line is bad. */
function replay(text: string): Map<string, LogRecord> | null {
  const index = new Map<string, LogRecord>();
  for (const line of text.split('\n')) {
    if (line.length === 0) continue;
    const rec = decode(line);
    if (rec === null) return null;
    index.delete(rec.idem_key);
    index.set(rec.idem_key, rec);
  }
  return index;
}

const openRecords = (index: Map<string, LogRecord>): LogRecord[] => [...index.values()].filter((r) => isOpen(r.phase));

/** Opens (or creates) the booking send log under `data_dir` and replays it. */
export async function openSendLog(opts: {
  data_dir: string;
  clock: Clock;
  fs?: SendLogFs;
  platform?: NodeJS.Platform;
}): Promise<Result<BookingSendLog, SendLogError>> {
  // `opts` is read outside the try: a call with no options (the hooks' no-argument loaders)
  // rejects, so they get no log and fail closed.
  const fs: SendLogFs = opts.fs ?? nodeFs;
  const { clock } = opts;
  const platform = opts.platform ?? process.platform;
  const dir = join(opts.data_dir, LOG_DIR);
  const file = join(dir, LOG_FILE);
  const tmp = join(dir, TMP_FILE);
  let index = new Map<string, LogRecord>();
  let size = 0;
  let tail: Promise<unknown> = Promise.resolve();

  /**
   * Rewrites the latest record of every open key to the tmp file, fsyncs it and renames it
   * over the log. Linux makes the rename durable with a directory fsync; Windows has none,
   * so it reopens the log and checks it gives back the same open set.
   */
  async function rotate(): Promise<Result<void, SendLogError>> {
    const keep = openRecords(index);
    const bytes = new TextEncoder().encode(keep.map(encode).join(''));
    const h = await fs.open(tmp, 'w');
    try {
      await h.write(bytes);
      await h.sync();
    } finally {
      await h.close();
    }
    await fs.rename(tmp, file);
    size = bytes.length;
    if (platform === 'win32') {
      const back = replay(new TextDecoder().decode(await fs.readFile(file)));
      const want = keep.map(encode).join('');
      if (back === null || openRecords(back).map(encode).join('') !== want) return fail('Corrupt');
    } else {
      const d = await fs.open(dir, 'r');
      try {
        await d.sync();
      } finally {
        await d.close();
      }
    }
    for (const [k, r] of index) if (!isOpen(r.phase)) index.delete(k);
    return OK;
  }

  /** Evicts the oldest CONFIRMED entries while the index is over its cap. */
  function trim(): void {
    for (const [k, r] of index) {
      if (index.size <= INDEX_CAP) return;
      if (!isOpen(r.phase)) index.delete(k);
    }
  }

  /** Runs `fn` after every earlier call; appends never interleave. */
  function serial<T>(fn: () => Promise<T>): Promise<T> {
    const run = tail.then(fn, fn);
    tail = run.catch(() => undefined);
    return run;
  }

  /** Appends `rec` (fdatasynced unless `durable` is false) and indexes it; the file is restored on failure. */
  async function append(rec: LogRecord, durable: boolean, evict?: string): Promise<Result<void, SendLogError>> {
    const before = size;
    const bytes = new TextEncoder().encode(encode(rec));
    try {
      const h = await fs.open(file, 'a');
      try {
        await h.write(bytes);
        if (durable) await h.datasync();
      } finally {
        await h.close();
      }
    } catch {
      try {
        await fs.truncate(file, before);
      } catch {
        // Best effort; a torn tail is cut on the next open.
      }
      size = before;
      return fail('FsyncFailed');
    }
    size += bytes.length;
    if (evict !== undefined) index.delete(evict);
    index.delete(rec.idem_key);
    index.set(rec.idem_key, rec);
    if (platform !== 'win32' && size >= ROTATE_BYTES) {
      // The record is already durable; a failed rotation is retried on the next append or open.
      try {
        await rotate();
      } catch {
        // See above.
      }
    }
    return OK;
  }

  const at = (): string => new Date(clock.nowUtcMs()).toISOString();

  function guarded(fn: () => Promise<Result<void, SendLogError>>): Promise<Result<void, SendLogError>> {
    return serial(async () => {
      try {
        return await fn();
      } catch {
        return fail<void>('FsyncFailed');
      }
    });
  }

  try {
    await fs.mkdir(dir, { recursive: true });
    await fs.rm(tmp, { force: true });
    let raw: Uint8Array = new Uint8Array(0);
    try {
      raw = await fs.readFile(file);
    } catch (e) {
      if ((e as { code?: string }).code !== 'ENOENT') throw e;
    }
    size = raw.length;
    const lastNl = raw.lastIndexOf(0x0a);
    if (size > 0 && lastNl !== size - 1) {
      size = lastNl + 1;
      await fs.truncate(file, size);
    }
    const replayed = replay(new TextDecoder().decode(raw.subarray(0, size)));
    if (replayed === null) return fail('Corrupt');
    index = replayed;
    trim();
    if (size >= ROTATE_BYTES) {
      const r = await rotate();
      if (!r.ok) return r;
    }
  } catch {
    return fail('FsyncFailed');
  }

  const log: BookingSendLog = {
    attempting(rec) {
      return guarded(async () => {
        const known = index.get(rec.idem_key);
        if (known !== undefined && known.att >= rec.att) return fail('Corrupt');
        let evict: string | undefined;
        if (known === undefined && index.size >= INDEX_CAP) {
          evict = [...index.values()].find((r) => !isOpen(r.phase))?.idem_key;
          if (evict === undefined) return fail('Full');
        }
        const line: LogRecord = {
          idem_key: rec.idem_key,
          att: rec.att,
          phase: 'ATTEMPTING',
          ...(rec.caller_id === undefined ? {} : { caller_id: rec.caller_id }),
          at: at(),
        };
        return append(line, true, evict);
      });
    },
    accepted(rec) {
      return guarded(async () => {
        const known = index.get(rec.idem_key);
        if (known === undefined || known.att !== rec.att || !isOpen(known.phase)) return fail('Corrupt');
        return append({ idem_key: rec.idem_key, att: rec.att, phase: 'ACCEPTED', wa_msg_id: rec.wa_msg_id, at: at() }, true);
      });
    },
    confirmed(rec) {
      return guarded(async () => {
        const known = index.get(rec.idem_key);
        if (known === undefined || known.att !== rec.att || !isOpen(known.phase)) return fail('Corrupt');
        return append({ idem_key: rec.idem_key, att: rec.att, phase: 'CONFIRMED', at: at() }, false);
      });
    },
    async replayOpen() {
      return openRecords(index).map((r) => ({
        idem_key: r.idem_key,
        att: r.att,
        phase: r.phase as 'ATTEMPTING' | 'ACCEPTED',
        ...(r.wa_msg_id === undefined ? {} : { wa_msg_id: r.wa_msg_id }),
      }));
    },
    refetchDecision(item) {
      const known = index.get(item.idem_key);
      if (known === undefined || known.att < item.att) return { action: 'send' };
      const restart = known.phase === 'ATTEMPTING' ? 'unknown' : known.phase === 'ACCEPTED' ? 'ack' : 'none';
      return { action: 'skip', restart, att: known.att, ...(known.wa_msg_id === undefined ? {} : { wa_msg_id: known.wa_msg_id }) };
    },
  };
  return { ok: true, value: log };
}
