/**
 * M31 intake (U1.83): GOWA webhook -> map -> dedupe on msg_id -> fsynced queue -> handoff.
 *
 * On-disk encoding: one append-only file `<dir>/queue.log`, UTF-8, one JSON object per
 * line ending in "\n". Every append is written then fsynced (FileHandle.sync) before it
 * resolves. Record kinds:
 *   {"k":"Q","msg_id":"…","t0":<ms>,"msg":{…wa_inbound…}}   QUEUED entry (first one wins)
 *   {"k":"T1","msg_id":"…","t1":<ms>}                       t1 annotation for that entry
 *   {"k":"S","msg_id":"…","state":"CLAIMED|SENT|DONE|HELD|FAILED"}  state change
 * On open the log is replayed in order: a Q without a T1 gets t1 = t0, records for an
 * unknown msg_id and lines that do not parse are skipped, and a torn last line (no
 * trailing "\n") is truncated away so the next append starts on a fresh line.
 * A failed write or fsync truncates the file back to its length before the call.
 * No directory fsync is used (not portable to Windows).
 *
 * Media (CR-177): a real GOWA payload with `image` (checked first) or `document` is a file
 * message. `mediaSource` reads it: a string, or an object with a string `path`, equal to
 * `statics/media/<name>` (one plain path segment) is a download source; any other value (a
 * `url`-only object, an absolute path, `..`, a backslash, a scheme or host) is unavailable.
 * With `media` set on the handler, a download source is fetched from `<gowaUrl>/statics/media/
 * <name>` only (GET, no redirects, no auth, 10 s, 10 485 760 bytes at most), written and fsynced
 * to `<queueDir>/media/<sha256>` before the `Q` record, and `media_ref` is the lowercase hex
 * sha256. Anything that fails sets `media_ref` to `unavailable` and stores nothing. Text, ts and
 * reply mapping are unchanged; the handler's `t0` is still the arrival time.
 */
import { createHash } from "node:crypto";
import * as nodeFs from "node:fs/promises";
import type { IncomingMessage, ServerResponse } from "node:http";
import { join } from "node:path";
import type {
  BridgeState,
  Clock,
  Enqueued,
  MarkState,
  QueueEntry,
  Result,
  WaInbound,
  WebhookQueueError,
  WebhookResponse,
} from "./types.ts";

export type {
  BridgeState,
  Clock,
  Enqueued,
  MarkState,
  QueueEntry,
  Result,
  WaInbound,
  WebhookQueueError,
  WebhookResponse,
} from "./types.ts";

export const QUEUE_LOG_FILE = "queue.log";
export const DEFAULT_MAX_BODY_BYTES = 512 * 1024;
/** Subdirectory of the queue dir holding downloaded media until core has it (CR-177). */
export const MEDIA_DIR = "media";
/** `media_ref` of a file message whose bytes the bridge could not get (CR-177). */
export const MEDIA_UNAVAILABLE = "unavailable";
/** Largest media file (ADR-016; `docstore::MAX_BYTES`). */
export const MEDIA_MAX_BYTES = 10_485_760;
/** Cut-off for one media download from GOWA. */
export const MEDIA_DOWNLOAD_TIMEOUT_MS = 10_000;
const MEDIA_PREFIX = "statics/media/";

/** The fs calls the queue makes; injectable so tests can fail a write or fsync. */
export type QueueFs = Pick<typeof nodeFs, "open" | "readFile" | "truncate" | "mkdir">;

const MARK_STATES: ReadonlySet<string> = new Set<MarkState>(["CLAIMED", "SENT", "DONE", "HELD", "FAILED"]);
const RFC3339 = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?(Z|[+-]\d{2}:\d{2})$/;

function fail<T>(error: WebhookQueueError): Result<T> {
  return { ok: false, error };
}

function isObject(v: unknown): v is Record<string, unknown> {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

function errDetail(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

/**
 * Maps a parsed GOWA webhook body to `wa_inbound`; see evidence/U1.83/gowa-payload.md.
 * A body with a `payload` object is the real GOWA shape (docs/webhook-payload.md):
 * `{event, payload: {id, chat_id, from, body?, replied_to_id?, timestamp?}, timestamp?}`.
 * Its `ts` is `payload.timestamp`, else the top-level `timestamp`, else `receivedAtMs`
 * (the handler's receipt time). Any other body is read as the legacy assumed U1.83 shape
 * `{chat_id, sender_id, timestamp, message: {id, text?, media_ref?, replied_id?, is_edited?}}`.
 * Text is copied as data, never read.
 */
export function mapGowaPayload(body: unknown, receivedAtMs: number): Result<WaInbound> {
  if (!isObject(body)) return fail({ kind: "invalid_payload", field: "(body)" });
  if (isObject(body.payload)) return mapRealPayload(body, body.payload, receivedAtMs);
  const message = body.message;
  if (!isObject(message)) return fail({ kind: "invalid_payload", field: "message" });

  const required: Array<[keyof WaInbound, unknown, string]> = [
    ["msg_id", message.id, "message.id"],
    ["chat_jid", body.chat_id, "chat_id"],
    ["sender", body.sender_id, "sender_id"],
    ["ts", body.timestamp, "timestamp"],
  ];
  for (const [, value, field] of required) {
    if (typeof value !== "string" || value.length === 0) return fail({ kind: "invalid_payload", field });
  }
  const ts = body.timestamp as string;
  if (!RFC3339.test(ts)) return fail({ kind: "invalid_payload", field: "timestamp" });

  const out: WaInbound = {
    msg_id: message.id as string,
    chat_jid: body.chat_id as string,
    sender: body.sender_id as string,
    ts,
    edited: false,
  };
  if (message.text !== undefined) {
    if (typeof message.text !== "string") return fail({ kind: "invalid_payload", field: "message.text" });
    out.text = message.text;
  }
  if (message.media_ref !== undefined) {
    if (typeof message.media_ref !== "string") return fail({ kind: "invalid_payload", field: "message.media_ref" });
    out.media_ref = message.media_ref;
  }
  if (message.replied_id !== undefined) {
    if (typeof message.replied_id !== "string") return fail({ kind: "invalid_payload", field: "message.replied_id" });
    if (message.replied_id.length > 0) out.reply_to_msg_id = message.replied_id;
  }
  if (message.is_edited !== undefined) {
    if (typeof message.is_edited !== "boolean") return fail({ kind: "invalid_payload", field: "message.is_edited" });
    out.edited = message.is_edited;
  }
  return { ok: true, value: out };
}

function mapRealPayload(
  body: Record<string, unknown>,
  payload: Record<string, unknown>,
  receivedAtMs: number,
): Result<WaInbound> {
  const required: Array<[unknown, string]> = [
    [payload.id, "payload.id"],
    [payload.chat_id, "payload.chat_id"],
    [payload.from, "payload.from"],
  ];
  for (const [value, field] of required) {
    if (typeof value !== "string" || value.length === 0) return fail({ kind: "invalid_payload", field });
  }
  let ts = new Date(receivedAtMs).toISOString();
  const stamped: Array<[unknown, string]> = [
    [payload.timestamp, "payload.timestamp"],
    [body.timestamp, "timestamp"],
  ];
  for (const [value, field] of stamped) {
    if (value === undefined) continue;
    if (typeof value !== "string" || !RFC3339.test(value)) return fail({ kind: "invalid_payload", field });
    ts = value;
    break;
  }

  const out: WaInbound = {
    msg_id: payload.id as string,
    chat_jid: payload.chat_id as string,
    sender: payload.from as string,
    ts,
    edited: false,
  };
  if (payload.body !== undefined) {
    if (typeof payload.body !== "string") return fail({ kind: "invalid_payload", field: "payload.body" });
    out.text = payload.body;
  }
  if (payload.replied_to_id !== undefined) {
    if (typeof payload.replied_to_id !== "string") {
      return fail({ kind: "invalid_payload", field: "payload.replied_to_id" });
    }
    if (payload.replied_to_id.length > 0) out.reply_to_msg_id = payload.replied_to_id;
  }
  return { ok: true, value: out };
}

/** Where a real GOWA payload's file comes from (CR-177). */
export type MediaSource = { kind: "none" } | { kind: "unavailable" } | { kind: "download"; name: string };

/**
 * Reads `payload.image`, else `payload.document`. A string, or an object with a string `path`,
 * of exactly `statics/media/<name>` is `download`; `<name>` is one non-empty segment with no
 * `/`, `\`, `:`, `%` or control character and is not `.` or `..`. Any other value is
 * `unavailable`; neither key is `none`.
 */
export function mediaSource(payload: Record<string, unknown>): MediaSource {
  const value = payload.image !== undefined ? payload.image : payload.document;
  if (value === undefined) return { kind: "none" };
  const path = typeof value === "string" ? value : isObject(value) ? value.path : undefined;
  if (typeof path !== "string" || !path.startsWith(MEDIA_PREFIX)) return { kind: "unavailable" };
  const name = path.slice(MEDIA_PREFIX.length);
  const bad = /[\/\\:%\u0000-\u001f\u007f-\u009f]/;
  if (name.length === 0 || name === "." || name === ".." || bad.test(name)) return { kind: "unavailable" };
  return { kind: "download", name };
}

export type Fetch = (url: string, init: RequestInit) => Promise<Response>;

/** What the handler needs to fetch and keep media (CR-177). */
export interface MediaDeps {
  /** The bridge's own `--gowa-url`; the only host media is fetched from. */
  gowaUrl: string;
  fetch: Fetch;
  /** The queue dir; files go to `<queueDir>/media/<sha256>`. */
  queueDir: string;
  /** Resolves after `ms`, or early when `signal` aborts (clock.ts). */
  sleep: (ms: number, signal: AbortSignal) => Promise<void>;
  fs?: QueueFs;
}

/** GET `<gowaUrl>/statics/media/<name>`: the bytes, or undefined on any failure or over the cap. */
export async function downloadMedia(deps: MediaDeps, name: string): Promise<Uint8Array | undefined> {
  const controller = new AbortController();
  void deps.sleep(MEDIA_DOWNLOAD_TIMEOUT_MS, controller.signal).then(() => controller.abort());
  try {
    const url = `${deps.gowaUrl.replace(/\/+$/, "")}/${MEDIA_PREFIX}${encodeURIComponent(name)}`;
    const res = await deps.fetch(url, { method: "GET", redirect: "error", signal: controller.signal });
    if (res.status !== 200) {
      await res.body?.cancel().catch(() => undefined);
      return undefined;
    }
    const declared = Number(res.headers.get("content-length") ?? "0");
    if (declared > MEDIA_MAX_BYTES || res.body === null) {
      await res.body?.cancel().catch(() => undefined);
      return undefined;
    }
    const parts: Uint8Array[] = [];
    let total = 0;
    const reader = res.body.getReader();
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      total += value.length;
      if (total > MEDIA_MAX_BYTES) {
        await reader.cancel().catch(() => undefined);
        return undefined;
      }
      parts.push(value);
    }
    return Buffer.concat(parts);
  } catch {
    return undefined;
  } finally {
    controller.abort();
  }
}

/** Lowercase hex sha256 of `bytes`. */
export function sha256Hex(bytes: Uint8Array): string {
  return createHash("sha256").update(bytes).digest("hex");
}

/** Writes and fsyncs `<queueDir>/media/<sha>`. */
async function storeMedia(deps: MediaDeps, sha: string, bytes: Uint8Array): Promise<void> {
  const fs = deps.fs ?? nodeFs;
  const dir = join(deps.queueDir, MEDIA_DIR);
  await fs.mkdir(dir, { recursive: true });
  const handle = await fs.open(join(dir, sha), "w");
  try {
    await handle.write(bytes);
    await handle.sync();
  } finally {
    await handle.close();
  }
}

/** The final `media_ref` of a real payload's file, or undefined for a text message. */
async function resolveMedia(parsed: unknown, media: MediaDeps | undefined): Promise<string | undefined> {
  if (!isObject(parsed) || !isObject(parsed.payload)) return undefined;
  const source = mediaSource(parsed.payload);
  if (source.kind === "none") return undefined;
  if (source.kind === "unavailable" || media === undefined) return MEDIA_UNAVAILABLE;
  const bytes = await downloadMedia(media, source.name);
  if (bytes === undefined || bytes.length === 0) return MEDIA_UNAVAILABLE;
  const sha = sha256Hex(bytes);
  await storeMedia(media, sha, bytes);
  return sha;
}

export interface WebhookQueue {
  /** Appends one fsynced QUEUED entry, or returns the existing one for a known msg_id. */
  enqueue(msg: WaInbound, t0: number): Promise<Result<Enqueued>>;
  /** Appends one fsynced state record (for U1.84 to U1.86). */
  mark(msgId: string, state: MarkState): Promise<Result<QueueEntry>>;
  /** Unfinished entries (latest state not DONE or FAILED), in queue order. */
  pending(): QueueEntry[];
}

function copyEntry(e: QueueEntry): QueueEntry {
  return { ...e, msg: { ...e.msg } };
}

function replay(text: string, entries: Map<string, QueueEntry>): void {
  for (const line of text.split("\n")) {
    if (line.length === 0) continue;
    let rec: unknown;
    try {
      rec = JSON.parse(line);
    } catch {
      continue;
    }
    if (!isObject(rec) || typeof rec.msg_id !== "string") continue;
    const known = entries.get(rec.msg_id);
    if (rec.k === "Q") {
      if (known || typeof rec.t0 !== "number" || !isObject(rec.msg) || rec.msg.msg_id !== rec.msg_id) continue;
      entries.set(rec.msg_id, {
        msg_id: rec.msg_id,
        state: "QUEUED",
        t0: rec.t0,
        t1: rec.t0,
        msg: rec.msg as unknown as WaInbound,
      });
    } else if (rec.k === "T1" && known && typeof rec.t1 === "number") {
      known.t1 = rec.t1;
    } else if (rec.k === "S" && known && typeof rec.state === "string" && MARK_STATES.has(rec.state)) {
      known.state = rec.state as BridgeState;
    }
  }
}

/** Opens (or creates) the queue in `dir` and rebuilds state and the dedupe set from the log. */
export async function openWebhookQueue(opts: {
  dir: string;
  clock: Clock;
  fs?: QueueFs;
}): Promise<Result<WebhookQueue>> {
  const fs = opts.fs ?? nodeFs;
  const { clock } = opts;
  const file = join(opts.dir, QUEUE_LOG_FILE);
  const entries = new Map<string, QueueEntry>();
  const inflight = new Map<string, Promise<Result<Enqueued>>>();
  let size = 0;
  let tail: Promise<unknown> = Promise.resolve();

  try {
    await fs.mkdir(opts.dir, { recursive: true });
    let raw: Uint8Array = new Uint8Array(0);
    try {
      raw = await fs.readFile(file);
    } catch (e) {
      if ((e as { code?: string }).code !== "ENOENT") throw e;
    }
    size = raw.length;
    const lastNl = raw.lastIndexOf(0x0a);
    if (size > 0 && lastNl !== size - 1) {
      size = lastNl + 1;
      await fs.truncate(file, size);
    }
    replay(new TextDecoder().decode(raw.subarray(0, size)), entries);
  } catch (e) {
    return fail({ kind: "storage", detail: errDetail(e) });
  }

  /** Runs `fn` after every earlier append; appends never interleave. */
  function serial<T>(fn: () => Promise<T>): Promise<T> {
    const run = tail.then(fn, fn);
    tail = run.catch(() => undefined);
    return run;
  }

  async function append(record: object): Promise<void> {
    const bytes = new TextEncoder().encode(JSON.stringify(record) + "\n");
    const handle = await fs.open(file, "a");
    try {
      await handle.write(bytes);
      await handle.sync();
    } finally {
      await handle.close();
    }
    size += bytes.length;
  }

  async function rollback(to: number): Promise<void> {
    try {
      await fs.truncate(file, to);
    } catch {
      // Best effort; a leftover partial line is skipped on the next open.
    }
    size = to;
  }

  function enqueue(msg: WaInbound, t0: number): Promise<Result<Enqueued>> {
    const known = entries.get(msg.msg_id);
    if (known) return Promise.resolve({ ok: true, value: { entry: copyEntry(known), duplicate: true } });
    const running = inflight.get(msg.msg_id);
    if (running) {
      return running.then((r) => (r.ok ? { ok: true, value: { entry: r.value.entry, duplicate: true } } : r));
    }
    const job = serial(async (): Promise<Result<Enqueued>> => {
      const before = size;
      try {
        await append({ k: "Q", msg_id: msg.msg_id, t0, msg });
        const t1 = clock.nowMs();
        await append({ k: "T1", msg_id: msg.msg_id, t1 });
        const entry: QueueEntry = { msg_id: msg.msg_id, state: "QUEUED", t0, t1, msg: { ...msg } };
        entries.set(msg.msg_id, entry);
        return { ok: true, value: { entry: copyEntry(entry), duplicate: false } };
      } catch (e) {
        await rollback(before);
        return fail({ kind: "storage", detail: errDetail(e) });
      }
    }).finally(() => inflight.delete(msg.msg_id));
    inflight.set(msg.msg_id, job);
    return job;
  }

  function mark(msgId: string, state: MarkState): Promise<Result<QueueEntry>> {
    if (!MARK_STATES.has(state)) return Promise.resolve(fail({ kind: "invalid_state", state: String(state) }));
    if (!entries.has(msgId)) return Promise.resolve(fail({ kind: "unknown_msg_id", msg_id: msgId }));
    return serial(async (): Promise<Result<QueueEntry>> => {
      const entry = entries.get(msgId) as QueueEntry;
      const before = size;
      try {
        await append({ k: "S", msg_id: msgId, state });
      } catch (e) {
        await rollback(before);
        return fail({ kind: "storage", detail: errDetail(e) });
      }
      entry.state = state;
      return { ok: true, value: copyEntry(entry) };
    });
  }

  function pending(): QueueEntry[] {
    return [...entries.values()].filter((e) => e.state !== "DONE" && e.state !== "FAILED").map(copyEntry);
  }

  return { ok: true, value: { enqueue, mark, pending } };
}

const STATUS: Record<WebhookQueueError["kind"], number> = {
  body_too_large: 413,
  body_read: 400,
  invalid_json: 400,
  invalid_payload: 400,
  storage: 503,
  unknown_msg_id: 500,
  invalid_state: 500,
};

function errorResponse(error: WebhookQueueError): WebhookResponse {
  return { status: STATUS[error.kind], body: { error: error.kind }, error };
}

export interface WebhookHandler {
  /** Framework-free: raw body in, answer out. Never throws. */
  handle(raw: Uint8Array | string): Promise<WebhookResponse>;
  /** Thin node:http adapter: reads the body with the size cap, then calls `handle`. */
  node(req: IncomingMessage, res: ServerResponse): void;
}

export function createWebhookHandler(opts: {
  queue: WebhookQueue;
  clock: Clock;
  handoff: (entry: QueueEntry) => unknown;
  maxBodyBytes?: number;
  /** Media download and storage (CR-177); without it every file message is `unavailable`. */
  media?: MediaDeps;
}): WebhookHandler {
  const { queue, clock, handoff, media } = opts;
  const maxBodyBytes = opts.maxBodyBytes ?? DEFAULT_MAX_BODY_BYTES;

  function fireHandoff(entry: QueueEntry): void {
    try {
      Promise.resolve(handoff(entry)).catch(() => undefined);
    } catch {
      // Hand-off failures never change the answer or the queue; pending() replays it.
    }
  }

  async function accept(t0: number, raw: Uint8Array | string | WebhookQueueError): Promise<WebhookResponse> {
    try {
      if (typeof raw === "object" && "kind" in raw) return errorResponse(raw);
      const bytes = typeof raw === "string" ? new TextEncoder().encode(raw) : raw;
      if (bytes.length > maxBodyBytes) return errorResponse({ kind: "body_too_large", limit: maxBodyBytes });
      let parsed: unknown;
      try {
        parsed = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(bytes));
      } catch {
        return errorResponse({ kind: "invalid_json" });
      }
      const mapped = mapGowaPayload(parsed, t0);
      if (!mapped.ok) return errorResponse(mapped.error);
      const mediaRef = await resolveMedia(parsed, media);
      if (mediaRef !== undefined) mapped.value.media_ref = mediaRef;
      const queued = await queue.enqueue(mapped.value, t0);
      if (!queued.ok) return errorResponse(queued.error);
      if (!queued.value.duplicate) fireHandoff(queued.value.entry);
      return { status: 200, body: { msg_id: queued.value.entry.msg_id, state: "QUEUED" } };
    } catch (e) {
      return errorResponse({ kind: "storage", detail: errDetail(e) });
    }
  }

  function handle(raw: Uint8Array | string): Promise<WebhookResponse> {
    return accept(clock.nowMs(), raw);
  }

  function node(req: IncomingMessage, res: ServerResponse): void {
    const t0 = clock.nowMs();
    const chunks: Uint8Array[] = [];
    let received = 0;
    let done = false;
    const finish = (input: Uint8Array | WebhookQueueError): void => {
      if (done) return;
      done = true;
      void accept(t0, input).then((r) => {
        res.statusCode = r.status;
        res.setHeader("content-type", "application/json");
        res.end(JSON.stringify(r.body));
      });
    };
    req.on("data", (chunk: Uint8Array) => {
      received += chunk.length;
      if (received > maxBodyBytes) {
        chunks.length = 0;
        finish({ kind: "body_too_large", limit: maxBodyBytes });
      } else if (!done) {
        chunks.push(chunk);
      }
    });
    req.on("end", () => finish(Buffer.concat(chunks)));
    req.on("error", (e: Error) => finish({ kind: "body_read", detail: e.message }));
  }

  return { handle, node };
}
