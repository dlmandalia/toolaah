/**
 * M31 outbox unit (U1.85): long-poll `GET /wa/outbox`, send each item through GOWA,
 * then `POST /wa/outbox/{id}/ack` (contracts/openapi/paths/wa.yaml; WaBridge::outbox/ack).
 * A keyed row (`claim_key`, else `reply_to`) is acked with its claim's t0/t1 stamps; a
 * post-only row (neither) is acked with the send time as every stamp, so core learns the
 * sent GOWA id and marks the row done only then (CR-166). A failed send is never acked.
 * Every dependency is injected. Errors come back as typed values (contracts/errors.toml);
 * nothing is thrown out of `pollOnce` or `run`. `query_escalate` rows go only through
 * `query_escalate_send_hook.ts` (CR-033). `booking_post` rows go only to the injected
 * `BookingPort` (`booking_send_hook.ts`, CR-031); without one they fail closed.
 * `reply`/`holding` rows to `@s.whatsapp.net` and `@lid` DMs (jid normalised) pass
 * `dm_send_limit.ts` first; one over the limit is neither sent nor acked and comes back as
 * `BUSY` for core's lease retry (#964, #966).
 */

// @ts-expect-error TS5097: node runs the .ts sources directly and tsconfig has no allowImportingTsExtensions.
import { createQueryEscalateHook } from './query_escalate_send_hook.ts';
import type { QueryEscalateDeps } from './query_escalate_send_hook.ts';
import type { BookingSendMsg } from './booking_send_hook.ts';
// @ts-expect-error TS5097: node runs the .ts sources directly and tsconfig has no allowImportingTsExtensions.
import { createDmSendLimit, dmLimitKey } from './dm_send_limit.ts';

/** `wait_ms` on every long-poll; the contract maximum (paths/wa.yaml). */
export const WAIT_MS = 25000;
/** Sends in flight per page (04-lld/01-budgets-edge.md row M31). */
export const MAX_IN_FLIGHT = 16;
/** Sliding window for the DM send limit (04-lld/01-budgets-edge.md row M31). */
export const DM_WINDOW_MS = 60000;
/** `reply`/`holding` sends to one normalised `@s.whatsapp.net` or `@lid` jid per window (04-lld/01-budgets-edge.md row M31). */
export const DM_PER_RECIPIENT_MAX = 5;
/** `reply`/`holding` sends to all `@s.whatsapp.net` and `@lid` jids per window (04-lld/01-budgets-edge.md row M31). */
export const DM_GLOBAL_MAX = 30;
/** Taken off a `booking_post` lease for the round trip (04-lld/08-delta-v042-budgets.md §4). */
export const LEASE_RTT_MARGIN_MS = 1000;

const KINDS = ['reply', 'react', 'file', 'holding', 'query_escalate', 'booking_post'] as const;
export type WaOutboxKind = (typeof KINDS)[number];

/** One outbox item (paths/wa.yaml `getWaOutbox` 200). */
export interface WaOutboxItem {
  id: number;
  chat_jid: string;
  kind: WaOutboxKind;
  reply_to: string | null;
  text?: string;
  emoji?: string;
  doc_ref?: string;
  claim_key?: string;
  /** `query_escalate` and `booking_post` only. */
  attempt_no?: number;
  lease_remaining_ms?: number;
  /** `booking_post` only. */
  idem_key?: string;
  payload?: unknown;
  caller_id?: string;
}

export interface WaOutboxPage {
  items: WaOutboxItem[];
  next_cursor: string | null;
}

/** Ack body (paths/wa.yaml `ackWaOutbox`). All times RFC 3339. */
export interface WaAck {
  gowa_msg_id: string;
  sent_at: string;
  t0: string;
  t1: string;
  t7: string;
}

/** An error as the core client reports it: an errors.toml code and num. */
export interface CoreError {
  code: string;
  num: number;
}

export type CoreResult<T> = { ok: true; value: T } | { ok: false; error: CoreError };

export type ErrorSource = 'core' | 'gowa' | 'page' | 'stamps' | 'booking' | 'limit';

export interface OutboxError {
  code: string;
  num: number;
  source: ErrorSource;
  outbox_id?: number;
  message?: string;
}

export interface OutboxCore {
  outbox(cursor: string | null, waitMs: number): Promise<CoreResult<WaOutboxPage>>;
  ack(id: number, body: WaAck, idempotencyKey: string): Promise<CoreResult<unknown>>;
}

export type GowaResult = { ok: true; gowa_msg_id: string } | { ok: false; message: string };

export interface GowaSender {
  sendText(chatJid: string, text: string, quote: string | null): Promise<GowaResult>;
  sendReact(chatJid: string, msgId: string, emoji: string): Promise<GowaResult>;
  sendFile(chatJid: string, docRef: string): Promise<GowaResult>;
}

/** Current wall time as RFC 3339. */
export interface WallClock {
  now(): string;
}

/** The bridge's own webhook (t0) and fsync (t1) stamps, RFC 3339. */
export interface Stamps {
  t0: string;
  t1: string;
}

export interface StampsLookup {
  /** Keyed by the item's `claim_key`, else its `reply_to`. Null when unknown. */
  lookup(key: string): Promise<Stamps | null> | Stamps | null;
}

export interface OutboxSenderDeps {
  core: OutboxCore;
  gowa: GowaSender;
  clock: WallClock;
  /** Monotonic time for the DM send limit (clock.ts `Clock`). */
  monotonic: { monotonicMs(): number };
  stamps: StampsLookup;
  /** `/unknown`, `/fail` and the SendLog loader for `query_escalate`; without it those rows fail closed. */
  queryEscalate?: QueryEscalateDeps;
  /** The only path for `booking_post`; without it those rows fail closed. */
  booking?: BookingPort;
}

export type PollResult =
  | { ok: true; cursor: string | null; errors: OutboxError[] }
  | { ok: false; error: OutboxError };

/** The part of an `AbortSignal` the loop reads (the package has no DOM or Node types). */
export interface AbortSignalLike {
  readonly aborted: boolean;
}

export interface RunOptions {
  signal: AbortSignalLike;
  /** Receives the per-item errors of each page; they do not stop the loop. */
  onErrors?: (errors: OutboxError[]) => void;
}

/** `run` resolves with the last cursor, plus the poll-level error that stopped it, if any. */
export interface RunResult {
  cursor: string | null;
  error?: OutboxError;
}

/** The `booking_post` send path (`createBookingPort` in booking_send_hook.ts). */
export interface BookingPort {
  send(msg: BookingSendMsg, signal: AbortSignalLike): Promise<OutboxError | null>;
  replay(signal: AbortSignalLike): Promise<OutboxError[]>;
}

/** Per-page context for the booking path: when the page arrived and the run's signal. */
interface PageContext {
  receivedAt: number;
  signal: AbortSignalLike;
}

export interface OutboxSender {
  pollOnce(cursor: string | null): Promise<PollResult>;
  run(opts: RunOptions): Promise<RunResult>;
  /** Reports the open `query_escalate` log keys left by a restart; `run` calls it once. */
  replay(): Promise<OutboxError[]>;
}

const VALIDATION = { code: 'VALIDATION', num: 1001 };
const NOT_FOUND = 1003;
const INTERNAL = { code: 'INTERNAL', num: 9001 };
const BUSY = { code: 'BUSY', num: 3004 };
/** The signal a direct `pollOnce` hands the booking port. */
const NEVER_ABORTED: AbortSignalLike = { aborted: false };

const ITEM_KEYS = new Set([
  'id',
  'chat_jid',
  'kind',
  'reply_to',
  'text',
  'emoji',
  'doc_ref',
  'claim_key',
  'attempt_no',
  'lease_remaining_ms',
  'idem_key',
  'payload',
  'caller_id',
]);
/** Allowed only on `booking_post` items. */
const BOOKING_KEYS = ['idem_key', 'payload', 'caller_id'] as const;
const PAGE_KEYS = new Set(['items', 'next_cursor']);

const describe = (e: unknown): string => (e instanceof Error ? e.message : String(e));

const internal = (source: ErrorSource, outboxId: number | undefined, message: string): OutboxError => ({
  ...INTERNAL,
  source,
  ...(outboxId === undefined ? {} : { outbox_id: outboxId }),
  message,
});

const fromCore = (error: CoreError, outboxId?: number): OutboxError => ({
  code: error.code,
  num: error.num,
  source: 'core',
  ...(outboxId === undefined ? {} : { outbox_id: outboxId }),
});

const isObject = (v: unknown): v is Record<string, unknown> =>
  typeof v === 'object' && v !== null && !Array.isArray(v);

const isOptString = (v: unknown): boolean => v === undefined || typeof v === 'string';

const isInt = (v: unknown): v is number => typeof v === 'number' && Number.isInteger(v);

/** Returns why the item breaks the schema, or null when it is valid. */
function itemProblem(v: unknown, i: number): string | null {
  if (!isObject(v)) return `items[${i}] is not an object`;
  const extra = Object.keys(v).find((k) => !ITEM_KEYS.has(k));
  if (extra !== undefined) return `items[${i}].${extra} is not allowed`;
  if (typeof v.id !== 'number' || !Number.isInteger(v.id) || v.id < 1) return `items[${i}].id must be an integer >= 1`;
  if (typeof v.chat_jid !== 'string' || v.chat_jid === '') return `items[${i}].chat_jid must be a non-empty string`;
  if (typeof v.kind !== 'string' || !(KINDS as readonly string[]).includes(v.kind)) return `items[${i}].kind is not in the enum`;
  if (!('reply_to' in v) || (v.reply_to !== null && typeof v.reply_to !== 'string')) return `items[${i}].reply_to must be a string or null`;
  for (const k of ['text', 'emoji', 'doc_ref', 'claim_key'] as const) {
    if (!isOptString(v[k])) return `items[${i}].${k} must be a string`;
  }
  if ((v.kind === 'reply' || v.kind === 'holding') && v.text === undefined) return `items[${i}] ${v.kind} needs text`;
  if (v.kind === 'react' && (v.emoji === undefined || v.reply_to === null)) return `items[${i}] react needs emoji and reply_to`;
  if (v.kind === 'file' && v.doc_ref === undefined) return `items[${i}] file needs doc_ref`;
  if (v.kind === 'booking_post') return bookingProblem(v, i);
  const bookingKey = BOOKING_KEYS.find((k) => k in v);
  if (bookingKey !== undefined) return `items[${i}].${bookingKey} is not allowed`;
  if (v.kind !== 'query_escalate') {
    if ('attempt_no' in v || 'lease_remaining_ms' in v) return `items[${i}] ${v.kind} takes no attempt_no or lease_remaining_ms`;
    return null;
  }
  if (v.reply_to !== null) return `items[${i}] query_escalate needs reply_to null`;
  if (typeof v.text !== 'string' || v.text === '') return `items[${i}] query_escalate needs non-empty text`;
  if (!isInt(v.attempt_no) || v.attempt_no < 1) return `items[${i}].attempt_no must be an integer >= 1`;
  if (!isInt(v.lease_remaining_ms)) return `items[${i}].lease_remaining_ms must be an integer`;
  return null;
}

function bookingProblem(v: Record<string, unknown>, i: number): string | null {
  if (typeof v.idem_key !== 'string' || v.idem_key === '') return `items[${i}].idem_key must be a non-empty string`;
  if (!isInt(v.attempt_no) || v.attempt_no < 1) return `items[${i}].attempt_no must be an integer >= 1`;
  if (v.payload === undefined) return `items[${i}] booking_post needs payload`;
  if (typeof v.lease_remaining_ms !== 'number' || !Number.isFinite(v.lease_remaining_ms)) {
    return `items[${i}].lease_remaining_ms must be a finite number`;
  }
  if (!isOptString(v.caller_id)) return `items[${i}].caller_id must be a string`;
  return null;
}

function pageProblem(v: unknown): string | null {
  if (!isObject(v)) return 'page is not an object';
  const extra = Object.keys(v).find((k) => !PAGE_KEYS.has(k));
  if (extra !== undefined) return `${extra} is not allowed`;
  if (!Array.isArray(v.items)) return 'items must be an array';
  if (!('next_cursor' in v) || (v.next_cursor !== null && typeof v.next_cursor !== 'string')) {
    return 'next_cursor must be a string or null';
  }
  for (let i = 0; i < v.items.length; i++) {
    const p = itemProblem(v.items[i], i);
    if (p !== null) return p;
  }
  return null;
}

/** Runs at most `limit` tasks at once; a waiting task holds no slot. */
function limiter(limit: number) {
  let active = 0;
  const queue: Array<() => void> = [];
  return async <T>(task: () => Promise<T>): Promise<T> => {
    if (active >= limit) await new Promise<void>((r) => queue.push(r));
    else active += 1;
    try {
      return await task();
    } finally {
      const next = queue.shift();
      if (next) next();
      else active -= 1;
    }
  };
}

export function createOutboxSender(deps: OutboxSenderDeps): OutboxSender {
  const { core, gowa, clock, stamps } = deps;
  /** Ack bodies for confirmed sends whose ack failed, keyed by outbox id. */
  const pending = new Map<number, WaAck>();
  /** Lives across pages and polls; a restart resets it. */
  const dmLimit = createDmSendLimit(deps.monotonic);
  const queryEscalate = createQueryEscalateHook({
    ack: (id, body, key) => core.ack(id, body, key),
    gowa,
    clock,
    deps: deps.queryEscalate,
  });

  /** Acks one id; keeps it pending on failure, drops it on success or 404. */
  async function ack(id: number, body: WaAck): Promise<OutboxError | null> {
    let r: CoreResult<unknown>;
    try {
      r = await core.ack(id, body, String(id));
    } catch (e) {
      pending.set(id, body);
      return internal('core', id, describe(e));
    }
    if (r.ok || r.error.num === NOT_FOUND) pending.delete(id);
    else pending.set(id, body);
    return r.ok ? null : fromCore(r.error, id);
  }

  async function send(item: WaOutboxItem): Promise<GowaResult> {
    const quote = item.reply_to;
    switch (item.kind) {
      case 'reply':
      case 'holding':
        return gowa.sendText(item.chat_jid, item.text ?? '', quote);
      case 'react':
        return gowa.sendReact(item.chat_jid, quote ?? '', item.emoji ?? '');
      case 'file':
        return gowa.sendFile(item.chat_jid, item.doc_ref ?? '');
      case 'query_escalate':
        // Never sent here: `handle` routes it to sendQueryEscalate.
        return { ok: false, message: 'query_escalate is sent only by its send hook' };
      case 'booking_post':
        // Never sent here: `handle` routes it to sendBooking.
        return { ok: false, message: 'booking_post is sent only by its send hook' };
    }
  }

  /** The only GOWA path for `query_escalate`; its ids never enter `pending`. */
  function sendQueryEscalate(item: WaOutboxItem): Promise<OutboxError[]> {
    return queryEscalate.send(item);
  }

  /** The one place a page row becomes a booking message (align with paths/booking_post.yaml, U2.46). */
  async function toBookingMsg(item: WaOutboxItem, receivedAt: number): Promise<BookingSendMsg> {
    const key = item.claim_key ?? item.reply_to;
    let found: Stamps | null = null;
    if (key !== undefined && key !== null) {
      try {
        found = (await stamps.lookup(key)) ?? null;
      } catch {
        found = null;
      }
    }
    return {
      outbox_id: item.id,
      idem_key: item.idem_key ?? '',
      att: item.attempt_no ?? 0,
      payload: item.payload,
      ...(item.caller_id === undefined ? {} : { caller_id: item.caller_id }),
      lease_deadline_ms: receivedAt + (item.lease_remaining_ms ?? 0) - LEASE_RTT_MARGIN_MS,
      stamps: found,
    };
  }

  /** The only path for `booking_post`; its ids never enter `pending`. */
  async function sendBooking(item: WaOutboxItem, page: PageContext): Promise<OutboxError[]> {
    if (!deps.booking) return [internal('booking', item.id, 'no booking port: booking_post is not sent')];
    try {
      const e = await deps.booking.send(await toBookingMsg(item, page.receivedAt), page.signal);
      return e ? [e] : [];
    } catch (e) {
      return [internal('booking', item.id, describe(e))];
    }
  }

  async function handle(item: WaOutboxItem, page: PageContext): Promise<OutboxError[]> {
    if (item.kind === 'query_escalate') return sendQueryEscalate(item);
    if (item.kind === 'booking_post') return sendBooking(item, page);
    const e = await handleGeneric(item);
    return e ? [e] : [];
  }

  async function handleGeneric(item: WaOutboxItem): Promise<OutboxError | null> {
    const waiting = pending.get(item.id);
    if (waiting) return ack(item.id, waiting);

    const dmKey = item.kind === 'reply' || item.kind === 'holding' ? dmLimitKey(item.chat_jid) : null;
    if (dmKey !== null) {
      const taken = dmLimit.take(dmKey);
      if (taken !== 'ok') return { ...BUSY, source: 'limit', outbox_id: item.id, message: `dm send limit: ${taken}` };
    }

    let sentAt: string;
    let gowaMsgId: string;
    try {
      const r = await send(item);
      if (!r.ok) return internal('gowa', item.id, r.message);
      gowaMsgId = r.gowa_msg_id;
      sentAt = clock.now();
    } catch (e) {
      return internal('gowa', item.id, describe(e));
    }

    const key = item.claim_key ?? item.reply_to;
    // A post-only row (the ask question, the Delivery post) has no claim to stamp: the
    // send time stands for every stamp, and the ack carries its GOWA id to core (CR-166).
    if (key === undefined || key === null) {
      return ack(item.id, { gowa_msg_id: gowaMsgId, sent_at: sentAt, t0: sentAt, t1: sentAt, t7: sentAt });
    }
    let found: Stamps | null;
    try {
      found = await stamps.lookup(key);
    } catch (e) {
      return internal('stamps', item.id, describe(e));
    }
    if (!found) return internal('stamps', item.id, `no stamps for ${key}`);

    return ack(item.id, { gowa_msg_id: gowaMsgId, sent_at: sentAt, t0: found.t0, t1: found.t1, t7: sentAt });
  }

  /** Sends a page: parallel up to the cap, reply_to items serialised per chat in page order. */
  async function dispatch(items: WaOutboxItem[], page: PageContext): Promise<OutboxError[]> {
    const slot = limiter(MAX_IN_FLIGHT);
    const chains = new Map<string, Promise<unknown>>();
    const results = items.map((item) => {
      if (item.reply_to === null) return slot(() => handle(item, page));
      const prev = chains.get(item.chat_jid) ?? Promise.resolve();
      const done = prev.then(() => slot(() => handle(item, page)));
      chains.set(item.chat_jid, done);
      return done;
    });
    return (await Promise.all(results)).flat();
  }

  async function poll(cursor: string | null, signal: AbortSignalLike): Promise<PollResult> {
    const errors: OutboxError[] = [];
    for (const [id, body] of [...pending]) {
      const e = await ack(id, body);
      if (e) errors.push(e);
    }
    errors.push(...(await queryEscalate.retryReports()));

    let r: CoreResult<WaOutboxPage>;
    try {
      r = await core.outbox(cursor, WAIT_MS);
    } catch (e) {
      return { ok: false, error: internal('core', undefined, describe(e)) };
    }
    const receivedAt = Date.now();
    if (!r.ok) return { ok: false, error: fromCore(r.error) };

    const problem = pageProblem(r.value);
    if (problem !== null) return { ok: false, error: { ...VALIDATION, source: 'page', message: problem } };

    errors.push(...(await dispatch(r.value.items, { receivedAt, signal })));
    return { ok: true, cursor: r.value.next_cursor ?? cursor, errors };
  }

  function pollOnce(cursor: string | null): Promise<PollResult> {
    return poll(cursor, NEVER_ABORTED);
  }

  function replay(): Promise<OutboxError[]> {
    return queryEscalate.replay();
  }

  /** The booking port's restart replay; a throwing port becomes one error, not a stopped loop. */
  async function replayBooking(booking: BookingPort, signal: AbortSignalLike): Promise<OutboxError[]> {
    try {
      return await booking.replay(signal);
    } catch (e) {
      return [internal('booking', undefined, describe(e))];
    }
  }

  async function run({ signal, onErrors }: RunOptions): Promise<RunResult> {
    const notify = (errors: OutboxError[]) => {
      if (errors.length === 0 || !onErrors) return;
      try {
        onErrors(errors);
      } catch {
        // A faulty reporter must not stop the loop.
      }
    };
    let cursor: string | null = null;
    if (!signal.aborted) notify(await replay());
    if (deps.booking && !signal.aborted) notify(await replayBooking(deps.booking, signal));
    while (!signal.aborted) {
      const r = await poll(cursor, signal);
      if (!r.ok) return { cursor, error: r.error };
      cursor = r.cursor;
      notify(r.errors);
    }
    return { cursor };
  }

  return { pollOnce, run, replay };
}
