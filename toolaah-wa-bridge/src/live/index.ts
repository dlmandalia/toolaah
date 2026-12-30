/**
 * M31 live wiring (U2.12; 04-lld/02-w2-wiring.md §4): joins the W1 bridge units (webhook_queue,
 * core_client, outbox_send, timer_clock, clock.ts) to a real core over the three `/v1/wa/*` routes.
 * It adds no queue, retry, outbox or timer logic of its own.
 *
 * Config: `{coreBaseUrl, tokenFile, outboundEnabled}`. The production entry (src/prod.ts, CR-209)
 * fills it from the `[wa]` table of `site.toml` (`core_url`, `token_file`, `outbound_enabled`);
 * the test entry fills it from flags. No env var is read. The token is read from `tokenFile` once
 * at start and never appears in a log event or an error.
 *
 * Shadow mode (FR-41, CR-209): sends are off unless `outboundEnabled` is exactly `true`; the safe
 * default lives here. `<stateDir>/shadow_suppressed.log` (shadow_store.ts) is opened on every start,
 * in both modes. Each outbox page is filtered before outbox_send sees it, for every row kind:
 * - a row already in the log is dropped, never sent and never acked (`shadow_skipped`), in either
 *   mode, so a row kept back while sends were off never goes out after they are turned on;
 * - with sends off, the row's id is fsynced into the log first, then the row is dropped and not
 *   acked (`shadow_suppressed`, `what: "outbox"`); if that write fails the row is dropped anyway
 *   (`shadow_log_failed`);
 * - with sends on, any other row passes through unchanged. `next_cursor` is never changed.
 * With sends off the 👀 reaction and the holding reply are not sent either (`shadow_suppressed`
 * with `what` `eyes` / `holding`; the holding mark is still written), and the GOWA wrapper returns
 * `{ok: false, message: 'shadow'}` without calling GOWA. Inbound (queue, media download and PUT,
 * `/v1/wa/inbound`, marks) is the same in both modes.
 *
 * Inbound: each queued entry goes through core_client `deliver` (Idempotency-Key = msg_id, relative
 * X-Elapsed-Ms from the stored t0, X-Budget-Ms = the 10 min give-up, 5 s per try, 503 / timeout /
 * network -> HELD and backoff 1..30 s, FAILED 10 min after t0). 202 -> CLAIMED plus one 👀 when
 * `eyes` is true; 200 -> DONE; any other answer -> FAILED with no retry.
 *
 * Holding rule (FR-11, 04-lld/00-claim-state.md §3): the timer is armed from the fsynced t1. At
 * t1 + 45 s the bridge sends one holding reply (no Q-ref; core issued none) only while the entry is
 * still QUEUED or HELD. A 202 or 200 cancels the timer; core's holding worker owns IN_PROGRESS. The
 * mark is fsynced in `<stateDir>/holding.log` before the send, so it goes out at most once per
 * msg_id, across restarts too.
 *
 * Outbox: outbox_send `pollOnce` in a loop; any poll error backs off 1..30 s and the loop goes on
 * until `stop()`. Restart: QUEUED / HELD / CLAIMED / SENT entries are resent under their msg_id and
 * timers are re-armed from the stored t1. At most 16 inbound deliveries and 16 GOWA sends are in
 * flight. An inbound slot is taken before core_client `deliver` starts its first 5 s try, so
 * waiting for a slot never counts as a try; a slot is held through that entry's backoff sleeps.
 * An inbound waits only for a still-pending `reply_to_msg_id` of the same chat.
 *
 * Media (CR-177): when `media_ref` is a 64-char lowercase hex sha256 and `<stateDir>/media/<sha>`
 * exists, `post` first sends `PUT /v1/wa/media/<sha>` (raw bytes, the bearer, a `Content-Type`
 * sniffed from the leading bytes, 30 s per try) inside the same inbound slot. 200 / 201 deletes
 * the local file and the inbound goes on as above. 503, a timeout or a network error retries on
 * the core_client backoff (the first retry marks HELD; past the 10 min give-up the entry is
 * FAILED). Any other status logs `media_upload_failed` and posts the inbound with `media_ref`
 * `unavailable`, so the group gets core's error reply. A missing local file (the upload finished
 * before a restart), a text message and the `unavailable` marker make no PUT.
 */
import { readFile, rm } from 'node:fs/promises';
import { join } from 'node:path';

import type { Clock } from '../clock.ts';
import type {
  Clock as CoreClock,
  CoreClient,
  CoreClientConfig,
  CoreClientError,
  DeliveryOutcome,
  RetryableError,
  Transport,
} from '../core_client/index.ts';
// @ts-expect-error TS5097: node runs the .ts sources directly and tsconfig has no allowImportingTsExtensions.
import { BACKOFF_CAP_MS, BACKOFF_MS, GIVE_UP_MS, TRY_TIMEOUT_MS } from '../core_client/index.ts';
import type {
  CoreError,
  GowaResult,
  GowaSender,
  OutboxCore,
  OutboxError,
  OutboxSender,
  OutboxSenderDeps,
  WaOutboxItem,
  WaOutboxPage,
} from '../outbox_send/index.ts';
// @ts-expect-error TS5097: see above.
import { MAX_IN_FLIGHT } from '../outbox_send/index.ts';
import type { HoldingDue, HoldingStore, PendingEntry, TimerClock, TimerClockOptions } from '../timer_clock/index.ts';
import type { BridgeState, MarkState, QueueEntry, QueueFs, WaInbound, WebhookQueue } from '../webhook_queue/index.ts';
// @ts-expect-error TS5097: see above.
import { MEDIA_DIR, MEDIA_UNAVAILABLE } from '../webhook_queue/index.ts';
// @ts-expect-error TS5097: see above.
import { openHoldingMarks } from './holding_store.ts';
import type { HoldingMarks } from './holding_store.ts';
// @ts-expect-error TS5097: see above.
import { openShadowSuppressed } from './shadow_store.ts';
import type { ShadowSuppressed } from './shadow_store.ts';

export const EYES = '👀';
/** The bridge's own holding reply (core-down case). No Q-ref: core has issued none. */
export const HOLDING_TEXT = 'Received. We are working on it and will reply shortly.';
/** X-Budget-Ms: the bridge retry window (04-lld/00-claim-state.md §2, step 10). */
export const BUDGET_MS: number = GIVE_UP_MS;
/** Per-try cut-off of the media `PUT` (CR-177). */
export const MEDIA_PUT_TIMEOUT_MS = 30_000;

const SHA256_HEX = /^[0-9a-f]{64}$/;

/** `Content-Type` from the leading bytes: PDF, xlsx, JPEG, PNG, else octet-stream. */
export function sniffMime(bytes: Uint8Array): string {
  const starts = (sig: number[]): boolean => sig.every((b, i) => bytes[i] === b);
  if (starts([0x25, 0x50, 0x44, 0x46, 0x2d])) return 'application/pdf';
  if (starts([0x50, 0x4b, 0x03, 0x04])) return 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet';
  if (starts([0xff, 0xd8, 0xff])) return 'image/jpeg';
  if (starts([0x89, 0x50, 0x4e, 0x47])) return 'image/png';
  return 'application/octet-stream';
}

export interface LiveConfig {
  coreBaseUrl: string;
  /** Path of the bridge bearer secret file, e.g. /run/secrets/core_bridge_token. */
  tokenFile: string;
  /** WhatsApp sends (FR-41). Anything but `true` is shadow mode: nothing goes to GOWA. */
  outboundEnabled?: boolean;
}

export type Fetch = (url: string, init: RequestInit) => Promise<Response>;

export interface LiveDeps {
  clock: Clock;
  queue: WebhookQueue;
  gowa: GowaSender;
  fetch: Fetch;
  /** Directory of `holding.log` and `shadow_suppressed.log` (the queue directory). */
  stateDir: string;
  /** fs for both logs; the same seam as the queue's `fs`. Defaults to node:fs/promises. */
  stateFs?: QueueFs;
  createCoreClient: (deps: { config: CoreClientConfig; clock: CoreClock; transport: Transport }) => CoreClient;
  createOutboxSender: (deps: OutboxSenderDeps) => OutboxSender;
  createTimer: (options: TimerClockOptions) => TimerClock;
  log: (event: LiveEvent) => void;
}

/** Start-up errors. They carry kinds and fs error codes only, never file contents. */
export type LiveStartError =
  | { kind: 'missing_config'; key: keyof LiveConfig }
  | { kind: 'token_file_unreadable'; code: string }
  | { kind: 'token_file_empty' }
  | { kind: 'storage'; code: string };

export type LiveStart = { ok: true; value: LiveHandle } | { ok: false; error: LiveStartError };

export type LiveEvent =
  | { event: 'inbound_held'; msg_id: string }
  | { event: 'inbound_failed'; msg_id: string; kind: CoreClientError['kind']; status?: number; code?: string }
  | { event: 'queue_error'; msg_id: string; kind: string }
  | { event: 'send_failed'; msg_id: string; what: 'holding' | 'eyes'; message: string }
  | { event: 'timer_error'; code: string; msg_id?: string }
  | { event: 'outbox_poll_failed'; code: string; num: number; retry_in_ms: number }
  | { event: 'outbox_errors'; errors: OutboxError[] }
  | { event: 'media_upload_failed'; msg_id: string; status: number }
  | { event: 'shadow_skipped'; outbox_id: number; kind: string }
  | { event: 'shadow_suppressed'; what: 'outbox'; outbox_id: number; kind: string }
  | { event: 'shadow_suppressed'; what: 'eyes' | 'holding'; msg_id: string }
  | { event: 'shadow_log_failed'; outbox_id: number; code: string };

export interface LiveHandle {
  /** Webhook hand-off for a newly queued entry (createWebhookHandler `handoff`). */
  handoff(entry: QueueEntry): void;
  /** Stops polling, timers and posting. Resolves once the outbox loop has ended. */
  stop(): Promise<void>;
}

interface Tracked {
  state: BridgeState;
  chat: string;
  t0: number;
  t1: number;
}

const NEVER = new Promise<void>(() => undefined);

function abortError(): Error {
  return Object.assign(new Error('aborted'), { name: 'AbortError' });
}

function fsCode(e: unknown): string {
  const code = (e as { code?: unknown }).code;
  return typeof code === 'string' ? code : 'UNKNOWN';
}

/** Formats a stored epoch-ms time as RFC 3339; reads no clock. */
function iso(ms: number): string {
  return new Date(ms).toISOString();
}

const isOutboxId = (v: unknown): v is number => typeof v === 'number' && Number.isSafeInteger(v) && v >= 1;

const unclaimed = (state: BridgeState | undefined): boolean => state === 'QUEUED' || state === 'HELD';

/** Runs at most `limit` tasks at once; a waiting task holds no slot. */
class Gate {
  readonly #limit: number;
  #active = 0;
  #waiting: Array<() => void> = [];

  constructor(limit: number) {
    this.#limit = limit;
  }

  async run<T>(task: () => Promise<T>): Promise<T> {
    if (this.#active < this.#limit) this.#active += 1;
    else await new Promise<void>((resolve) => this.#waiting.push(resolve));
    try {
      return await task();
    } finally {
      const next = this.#waiting.shift();
      if (next) next();
      else this.#active -= 1;
    }
  }
}

function coreError(status: number, body: string): CoreError {
  let p: Record<string, unknown> = {};
  try {
    const parsed: unknown = JSON.parse(body);
    if (typeof parsed === 'object' && parsed !== null) p = parsed as Record<string, unknown>;
  } catch {
    // Not problem+json.
  }
  return {
    code: typeof p.code === 'string' ? p.code : `HTTP_${status}`,
    num: typeof p.code_num === 'number' ? p.code_num : status,
  };
}

export async function startLive(config: LiveConfig, deps: LiveDeps): Promise<LiveStart> {
  if (!config.coreBaseUrl) return { ok: false, error: { kind: 'missing_config', key: 'coreBaseUrl' } };
  if (!config.tokenFile) return { ok: false, error: { kind: 'missing_config', key: 'tokenFile' } };
  let token: string;
  try {
    token = (await readFile(config.tokenFile, 'utf8')).trim();
  } catch (e) {
    return { ok: false, error: { kind: 'token_file_unreadable', code: fsCode(e) } };
  }
  if (token === '') return { ok: false, error: { kind: 'token_file_empty' } };
  let marks: HoldingMarks;
  let shadow: ShadowSuppressed;
  try {
    marks = await openHoldingMarks(deps.stateDir, deps.stateFs);
    shadow = await openShadowSuppressed(deps.stateDir, deps.stateFs);
  } catch (e) {
    return { ok: false, error: { kind: 'storage', code: fsCode(e) } };
  }
  const sendsOn = config.outboundEnabled === true;

  const { clock, queue, log } = deps;
  const baseUrl = config.coreBaseUrl.replace(/\/+$/, '');
  const authorization = `Bearer ${token}`;
  const stopper = new AbortController();
  const stopped = (): boolean => stopper.signal.aborted;
  const tracked = new Map<string, Tracked>();
  const active = new Map<string, Promise<void>>();
  const eyesSent = new Set<string>();
  const inboundGate = new Gate(MAX_IN_FLIGHT);
  const gowaGate = new Gate(MAX_IN_FLIGHT);

  /** Sleeps on clock.ts; after `stop()` it never resolves, so no stopped loop runs again. */
  function pause(ms: number, signal?: AbortSignal): Promise<void> {
    const s = signal ? AbortSignal.any([signal, stopper.signal]) : stopper.signal;
    return clock.sleepUntil(clock.monotonicMs() + ms, s).then(() => (stopped() ? NEVER : undefined));
  }

  const transport: Transport = async (req) => {
    if (stopped()) throw abortError();
    const res = await deps.fetch(req.url, {
      method: req.method,
      headers: req.headers,
      body: req.body,
      signal: AbortSignal.any([req.signal, stopper.signal]),
    });
    const headers: Record<string, string> = {};
    res.headers.forEach((value, name) => {
      headers[name] = value;
    });
    return { status: res.status, headers, body: await res.text() };
  };

  const core = deps.createCoreClient({
    config: { baseUrl, token },
    clock: { now: () => clock.nowUtcMs(), sleep: pause },
    transport,
  });

  /** One core call, cut at `timeoutMs` on clock.ts or by `stop()`. */
  async function coreFetch(
    path: string,
    init: { method: string; headers?: Record<string, string>; body?: string | Uint8Array },
    timeoutMs: number,
  ): Promise<{ status: number; body: string }> {
    const controller = new AbortController();
    const signal = AbortSignal.any([controller.signal, stopper.signal]);
    void clock.sleepUntil(clock.monotonicMs() + timeoutMs, signal).then(() => controller.abort());
    try {
      const res = await deps.fetch(`${baseUrl}${path}`, {
        ...init,
        headers: { Authorization: authorization, ...init.headers },
        signal,
      });
      return { status: res.status, body: await res.text() };
    } finally {
      controller.abort();
    }
  }

  const outboxCore: OutboxCore = {
    async outbox(cursor, waitMs) {
      const query = new URLSearchParams({ wait_ms: String(waitMs) });
      if (cursor !== null) query.set('cursor', cursor);
      const r = await coreFetch(`/v1/wa/outbox?${query}`, { method: 'GET' }, waitMs + TRY_TIMEOUT_MS);
      if (r.status !== 200) return { ok: false, error: coreError(r.status, r.body) };
      return { ok: true, value: await shadowFilter(JSON.parse(r.body) as WaOutboxPage) };
    },
    async ack(id, body, idempotencyKey) {
      const r = await coreFetch(
        `/v1/wa/outbox/${encodeURIComponent(String(id))}/ack`,
        {
          method: 'POST',
          headers: { 'Content-Type': 'application/json', 'Idempotency-Key': idempotencyKey },
          body: JSON.stringify(body),
        },
        TRY_TIMEOUT_MS,
      );
      return r.status === 200 ? { ok: true, value: null } : { ok: false, error: coreError(r.status, r.body) };
    },
  };

  /**
   * The shadow page filter (module doc). A page that is not an object with an `items` array, and
   * an item with no valid id, pass through for outbox_send to reject the page as before.
   */
  async function shadowFilter(page: WaOutboxPage): Promise<WaOutboxPage> {
    if (typeof page !== 'object' || page === null || !Array.isArray(page.items)) return page;
    const items: WaOutboxItem[] = [];
    for (const item of page.items) {
      const id: unknown = (item as { id?: unknown } | null)?.id;
      if (!isOutboxId(id)) {
        items.push(item);
        continue;
      }
      if (shadow.has(id)) {
        log({ event: 'shadow_skipped', outbox_id: id, kind: item.kind });
        continue;
      }
      if (sendsOn) {
        items.push(item);
        continue;
      }
      try {
        await shadow.mark(id);
        log({ event: 'shadow_suppressed', what: 'outbox', outbox_id: id, kind: item.kind });
      } catch (e) {
        log({ event: 'shadow_log_failed', outbox_id: id, code: fsCode(e) });
      }
    }
    return { ...page, items };
  }

  // Second guard: with sends off nothing reaches deps.gowa.
  const shadowed = async (): Promise<GowaResult> => ({ ok: false, message: 'shadow' });
  const gowa: GowaSender = sendsOn
    ? {
        sendText: (chat, text, quote) => gowaGate.run(() => deps.gowa.sendText(chat, text, quote)),
        sendReact: (chat, msgId, emoji) => gowaGate.run(() => deps.gowa.sendReact(chat, msgId, emoji)),
        sendFile: (chat, docRef) => gowaGate.run(() => deps.gowa.sendFile(chat, docRef)),
      }
    : { sendText: shadowed, sendReact: shadowed, sendFile: shadowed };

  const outbox = deps.createOutboxSender({
    core: outboxCore,
    gowa,
    clock: { now: () => iso(clock.nowUtcMs()) },
    monotonic: clock,
    stamps: {
      // Ack times are metrics only; an unknown msg_id (e.g. finished before a restart) gets now.
      lookup(key) {
        const t = tracked.get(key);
        const now = clock.nowUtcMs();
        return { t0: iso(t?.t0 ?? now), t1: iso(t?.t1 ?? now) };
      },
    },
  });

  async function mark(msgId: string, state: MarkState): Promise<void> {
    if (stopped()) return;
    const t = tracked.get(msgId);
    if (t) t.state = state;
    const r = await queue.mark(msgId, state);
    if (!r.ok) log({ event: 'queue_error', msg_id: msgId, kind: r.error.kind });
  }

  async function send(msgId: string, what: 'holding' | 'eyes', call: () => ReturnType<GowaSender['sendText']>) {
    let message: string | undefined;
    try {
      const r = await call();
      if (!r.ok) message = r.message;
    } catch (e) {
      message = e instanceof Error ? e.message : String(e);
    }
    if (message !== undefined) log({ event: 'send_failed', msg_id: msgId, what, message });
  }

  function onHoldingDue(due: HoldingDue): void {
    if (stopped() || !unclaimed(tracked.get(due.msgId)?.state)) return;
    if (!sendsOn) {
      log({ event: 'shadow_suppressed', what: 'holding', msg_id: due.msgId });
      return;
    }
    void send(due.msgId, 'holding', () => gowa.sendText(due.chatJid, HOLDING_TEXT, due.msgId));
  }

  const toPending = (e: QueueEntry): PendingEntry => ({
    msgId: e.msg_id,
    chatJid: e.msg.chat_jid,
    t1Ms: e.t1,
    holdingMarked: marks.has(e.msg_id),
  });

  const store: HoldingStore = {
    listPending: async () => queue.pending().filter((e) => unclaimed(e.state)).map(toPending),
    markHoldingDue: (msgId) => marks.mark(msgId),
  };

  const timer = deps.createTimer({
    clock,
    store,
    onHoldingDue,
    onError: (e) => log({ event: 'timer_error', code: e.code, ...(e.msgId === undefined ? {} : { msg_id: e.msgId }) }),
  });

  function track(e: QueueEntry): void {
    if (!tracked.has(e.msg_id)) tracked.set(e.msg_id, { state: e.state, chat: e.msg.chat_jid, t0: e.t0, t1: e.t1 });
  }

  function held(id: string): void {
    if (stopped() || tracked.get(id)?.state === 'HELD') return;
    log({ event: 'inbound_held', msg_id: id });
    void mark(id, 'HELD');
  }

  /**
   * The media `PUT` for `entry` (module doc): the message to deliver next, or a FAILED outcome
   * once the give-up passes. Text, the marker and a missing local file need no PUT.
   */
  async function upload(entry: QueueEntry): Promise<{ msg: WaInbound } | { outcome: DeliveryOutcome }> {
    const sha = entry.msg.media_ref;
    if (sha === undefined || !SHA256_HEX.test(sha)) return { msg: entry.msg };
    const file = join(deps.stateDir, MEDIA_DIR, sha);
    let bytes: Uint8Array;
    try {
      bytes = await (deps.stateFs ?? { readFile }).readFile(file);
    } catch {
      return { msg: entry.msg };
    }
    const headers = { 'Content-Type': sniffMime(bytes) };
    for (let attempts = 1; ; attempts += 1) {
      let cause: RetryableError;
      try {
        const r = await coreFetch(`/v1/wa/media/${sha}`, { method: 'PUT', headers, body: bytes }, MEDIA_PUT_TIMEOUT_MS);
        if (r.status === 200 || r.status === 201) {
          await rm(file, { force: true }).catch(() => undefined);
          return { msg: entry.msg };
        }
        if (r.status !== 503) {
          log({ event: 'media_upload_failed', msg_id: entry.msg_id, status: r.status });
          return { msg: { ...entry.msg, media_ref: MEDIA_UNAVAILABLE } };
        }
        cause = { kind: 'unavailable', retryable: true, status: 503 };
      } catch (e) {
        const name = e instanceof Error ? e.name : 'Error';
        cause =
          name === 'AbortError'
            ? { kind: 'timeout', retryable: true, timeout_ms: MEDIA_PUT_TIMEOUT_MS }
            : { kind: 'network', retryable: true, name };
      }
      if (stopped()) return { msg: entry.msg };
      held(entry.msg_id);
      const wait = BACKOFF_MS[attempts - 1] ?? BACKOFF_CAP_MS;
      if (clock.nowUtcMs() + wait >= entry.t0 + GIVE_UP_MS) {
        return { outcome: { kind: 'failed', error: { kind: 'retry_exhausted', retryable: false, attempts, cause } } };
      }
      await pause(wait);
    }
  }

  async function post(entry: QueueEntry): Promise<void> {
    const id = entry.msg_id;
    const outcome = await inboundGate.run(async () => {
      const ready = await upload(entry);
      if ('outcome' in ready) return ready.outcome;
      return core.deliver(ready.msg, entry.t0, BUDGET_MS, (state) => {
        if (state === 'HELD') held(id);
      });
    });
    if (stopped()) return;
    timer.cancel(id);
    if (outcome.kind === 'failed') {
      const { error } = outcome;
      log({
        event: 'inbound_failed',
        msg_id: id,
        kind: error.kind,
        ...('status' in error ? { status: error.status } : {}),
        ...('code' in error && error.code !== undefined ? { code: error.code } : {}),
      });
      await mark(id, 'FAILED');
      return;
    }
    if (outcome.ack.kind === 'replay') {
      await mark(id, 'DONE');
      return;
    }
    const state = tracked.get(id)?.state;
    if (state !== 'CLAIMED' && state !== 'SENT') await mark(id, 'CLAIMED');
    if (outcome.ack.eyes && !eyesSent.has(id)) {
      eyesSent.add(id);
      if (!sendsOn) {
        log({ event: 'shadow_suppressed', what: 'eyes', msg_id: id });
        return;
      }
      await send(id, 'eyes', () => gowa.sendReact(entry.msg.chat_jid, id, EYES));
    }
  }

  function dispatch(entry: QueueEntry): void {
    if (stopped() || active.has(entry.msg_id)) return;
    track(entry);
    const dep = entry.msg.reply_to_msg_id;
    const before = dep !== undefined && tracked.get(dep)?.chat === entry.msg.chat_jid ? active.get(dep) : undefined;
    const run = (before ?? Promise.resolve())
      .then(() => post(entry))
      .catch(() => undefined)
      .finally(() => active.delete(entry.msg_id));
    active.set(entry.msg_id, run);
  }

  function reportErrors(errors: OutboxError[]): void {
    if (errors.length > 0) log({ event: 'outbox_errors', errors });
  }

  async function pollLoop(): Promise<void> {
    reportErrors(await outbox.replay());
    let cursor: string | null = null;
    let failures = 0;
    while (!stopped()) {
      const r = await outbox.pollOnce(cursor);
      if (stopped()) return;
      if (r.ok) {
        failures = 0;
        cursor = r.cursor;
        reportErrors(r.errors);
        continue;
      }
      const wait = BACKOFF_MS[failures] ?? BACKOFF_CAP_MS;
      failures += 1;
      log({ event: 'outbox_poll_failed', code: r.error.code, num: r.error.num, retry_in_ms: wait });
      await clock.sleepUntil(clock.monotonicMs() + wait, stopper.signal);
    }
  }

  // Restart: track first so an overdue timer sees the stored state, then re-arm, then resend.
  const unfinished = queue.pending();
  unfinished.forEach(track);
  try {
    await timer.start();
  } catch (e) {
    log({ event: 'timer_error', code: fsCode(e) });
  }
  unfinished.forEach(dispatch);
  const loop = pollLoop();

  return {
    ok: true,
    value: {
      handoff(entry) {
        if (stopped()) return;
        track(entry);
        const armed = timer.arm(toPending(entry));
        if (!armed.ok) log({ event: 'timer_error', code: armed.error.code, msg_id: entry.msg_id });
        dispatch(entry);
      },
      async stop() {
        stopper.abort();
        timer.stop();
        await loop;
      },
    },
  };
}
