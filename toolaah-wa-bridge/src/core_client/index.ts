/**
 * M31 core client (U1.84): posts one queued WA message to `POST /v1/wa/inbound`.
 * Each try is cut at 5 s. 503 / timeout / network failure -> HELD, then retry with the
 * same Idempotency-Key and body (backoff 1..30 s, give-up 10 min from t0; FR-76,
 * 04-lld/01-budgets-edge.md row M31). Clock and transport are injected. Nothing here
 * writes or logs: persisting HELD/FAILED belongs to the caller (U1.83 / U2.12).
 */

/** Request body of `/wa/inbound` (contracts/openapi/paths/wa.yaml). */
export interface WaInbound {
  msg_id: string;
  chat_jid: string;
  sender: string;
  /** Message time, RFC 3339. Body data only, never a header. */
  ts: string;
  /** Untrusted data, never instructions. Never logged or put in an error. */
  text?: string;
  media_ref?: string;
  reply_to_msg_id?: string;
  edited: boolean;
}

/** 202 -> accepted, 200 -> replay of the stored first body. */
export type InboundAck =
  | { kind: "accepted"; eyes: boolean }
  | { kind: "replay"; body: unknown };

export interface ProblemField {
  path: string;
  rule: string;
}

/** Problem fields kept from a problem+json body, when present. */
interface ProblemInfo {
  code?: string;
  code_num?: number;
  trace_id?: string;
}

export type RetryableError =
  | ({ kind: "unavailable"; retryable: true; status: 503; retry_after_ms?: number } & ProblemInfo)
  | { kind: "timeout"; retryable: true; timeout_ms: number }
  | { kind: "network"; retryable: true; name: string };

export type CoreClientError =
  | RetryableError
  | ({ kind: "unauthorized"; retryable: false; status: 401 } & ProblemInfo)
  | ({ kind: "validation"; retryable: false; status: 422; fields?: ProblemField[] } & ProblemInfo)
  | ({ kind: "internal"; retryable: false; status: 500 } & ProblemInfo)
  | { kind: "unexpected_response"; retryable: false; status: number }
  | { kind: "retry_exhausted"; retryable: false; attempts: number; cause: RetryableError };

export type InboundResult = { ok: true; ack: InboundAck } | { ok: false; error: CoreClientError };

export type DeliveryOutcome =
  | { kind: "delivered"; ack: InboundAck }
  | { kind: "failed"; error: CoreClientError };

export type BridgeState = "HELD" | "FAILED";

/** Monotonic ms clock. `sleep` resolves after `ms`, or early when `signal` aborts. */
export interface Clock {
  now(): number;
  sleep(ms: number, signal?: AbortSignal): Promise<void>;
}

export interface TransportRequest {
  url: string;
  method: "POST";
  headers: Record<string, string>;
  body: string;
  signal: AbortSignal;
}

export interface TransportResponse {
  status: number;
  headers: Record<string, string>;
  body: string;
}

export type Transport = (req: TransportRequest) => Promise<TransportResponse>;

export interface CoreClientConfig {
  baseUrl: string;
  token: string;
}

export interface CoreClient {
  inbound(msg: WaInbound, t0: number, budgetMs: number): Promise<InboundResult>;
  deliver(
    msg: WaInbound,
    t0: number,
    budgetMs: number,
    onState?: (state: BridgeState) => void,
  ): Promise<DeliveryOutcome>;
}

export const TRY_TIMEOUT_MS = 5_000;
export const BACKOFF_MS: readonly number[] = [1_000, 2_000, 4_000, 8_000, 16_000];
export const BACKOFF_CAP_MS = 30_000;
export const GIVE_UP_MS = 600_000;

/** Transport over global `fetch`, for live wiring (U2.12). Tests inject a mock. */
export const fetchTransport: Transport = async (req) => {
  const res = await fetch(req.url, {
    method: req.method,
    headers: req.headers,
    body: req.body,
    signal: req.signal,
  });
  const headers: Record<string, string> = {};
  res.headers.forEach((value, name) => {
    headers[name] = value;
  });
  return { status: res.status, headers, body: await res.text() };
};

export function createCoreClient(deps: {
  config: CoreClientConfig;
  clock: Clock;
  transport: Transport;
}): CoreClient {
  const { clock, transport } = deps;
  const url = `${deps.config.baseUrl.replace(/\/+$/, "")}/v1/wa/inbound`;
  const authorization = `Bearer ${deps.config.token}`;

  async function attempt(key: string, body: string, t0: number, budgetMs: number): Promise<InboundResult> {
    const controller = new AbortController();
    const headers: Record<string, string> = {
      Authorization: authorization,
      "Content-Type": "application/json",
      "Idempotency-Key": key,
      "X-Elapsed-Ms": String(Math.max(0, Math.floor(clock.now() - t0))),
      "X-Budget-Ms": String(budgetMs),
    };
    let sent: Promise<TransportResponse>;
    try {
      sent = transport({ url, method: "POST", headers, body, signal: controller.signal });
    } catch (e) {
      return { ok: false, error: networkError(e) };
    }
    const timer = clock.sleep(TRY_TIMEOUT_MS, controller.signal).then(() => "timeout" as const);
    const raced = await Promise.race([
      sent.then(
        (response) => ({ response }),
        (e: unknown) => ({ failure: e }),
      ),
      timer,
    ]);
    // Aborting either cuts the transport (timeout) or cancels the pending 5 s timer.
    controller.abort();
    if (raced === "timeout") {
      return { ok: false, error: { kind: "timeout", retryable: true, timeout_ms: TRY_TIMEOUT_MS } };
    }
    if ("failure" in raced) return { ok: false, error: networkError(raced.failure) };
    return mapResponse(raced.response);
  }

  return {
    inbound(msg, t0, budgetMs) {
      return attempt(msg.msg_id, contractBody(msg), t0, budgetMs);
    },

    async deliver(msg, t0, budgetMs, onState) {
      const notify = (state: BridgeState): void => {
        try {
          onState?.(state);
        } catch {
          // A caller callback failure must not turn into a rejection (no untyped throws).
        }
      };
      const key = msg.msg_id;
      const body = contractBody(msg);
      const deadline = t0 + GIVE_UP_MS;
      let attempts = 0;
      for (;;) {
        attempts += 1;
        const result = await attempt(key, body, t0, budgetMs);
        if (result.ok) return { kind: "delivered", ack: result.ack };
        const error = result.error;
        if (!error.retryable) return { kind: "failed", error };
        notify("HELD");
        const step = BACKOFF_MS[attempts - 1] ?? BACKOFF_CAP_MS;
        const wait =
          error.kind === "unavailable" && error.retry_after_ms !== undefined
            ? Math.min(Math.max(error.retry_after_ms, 0), BACKOFF_CAP_MS)
            : step;
        if (clock.now() + wait >= deadline) {
          notify("FAILED");
          return { kind: "failed", error: { kind: "retry_exhausted", retryable: false, attempts, cause: error } };
        }
        await clock.sleep(wait);
      }
    },
  };
}

/** JSON of the contract fields only; absent optional fields are omitted. */
function contractBody(msg: WaInbound): string {
  const body: WaInbound = {
    msg_id: msg.msg_id,
    chat_jid: msg.chat_jid,
    sender: msg.sender,
    ts: msg.ts,
    edited: msg.edited,
  };
  if (msg.text !== undefined) body.text = msg.text;
  if (msg.media_ref !== undefined) body.media_ref = msg.media_ref;
  if (msg.reply_to_msg_id !== undefined) body.reply_to_msg_id = msg.reply_to_msg_id;
  return JSON.stringify(body);
}

/** Only the error name is kept: a message could carry headers, URLs or message text. */
function networkError(e: unknown): RetryableError {
  const name = e instanceof Error ? e.name : "Error";
  return { kind: "network", retryable: true, name };
}

function parseJson(text: string): { value: unknown } | undefined {
  try {
    return { value: JSON.parse(text) };
  } catch {
    return undefined;
  }
}

function isRecord(v: unknown): v is Record<string, unknown> {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

function problemOf(text: string): Record<string, unknown> {
  const parsed = parseJson(text);
  return parsed && isRecord(parsed.value) ? parsed.value : {};
}

function problemInfo(p: Record<string, unknown>): ProblemInfo {
  const info: ProblemInfo = {};
  if (typeof p.code === "string") info.code = p.code;
  if (typeof p.code_num === "number") info.code_num = p.code_num;
  if (typeof p.trace_id === "string") info.trace_id = p.trace_id;
  return info;
}

function problemFields(v: unknown): ProblemField[] | undefined {
  if (!Array.isArray(v)) return undefined;
  const fields: ProblemField[] = [];
  for (const f of v) {
    if (isRecord(f) && typeof f.path === "string" && typeof f.rule === "string") {
      fields.push({ path: f.path, rule: f.rule });
    }
  }
  return fields;
}

function mapResponse(res: TransportResponse): InboundResult {
  const unexpected: InboundResult = {
    ok: false,
    error: { kind: "unexpected_response", retryable: false, status: res.status },
  };
  switch (res.status) {
    case 202: {
      const parsed = parseJson(res.body);
      if (!parsed || !isRecord(parsed.value) || typeof parsed.value.eyes !== "boolean") return unexpected;
      return { ok: true, ack: { kind: "accepted", eyes: parsed.value.eyes } };
    }
    case 200: {
      const parsed = parseJson(res.body);
      if (!parsed) return unexpected;
      return { ok: true, ack: { kind: "replay", body: parsed.value } };
    }
    case 503: {
      const p = problemOf(res.body);
      const error: RetryableError = { kind: "unavailable", retryable: true, status: 503, ...problemInfo(p) };
      if (typeof p.retry_after_ms === "number" && Number.isFinite(p.retry_after_ms)) {
        error.retry_after_ms = p.retry_after_ms;
      }
      return { ok: false, error };
    }
    case 401:
      return { ok: false, error: { kind: "unauthorized", retryable: false, status: 401, ...problemInfo(problemOf(res.body)) } };
    case 422: {
      const p = problemOf(res.body);
      const fields = problemFields(p.fields);
      return {
        ok: false,
        error: { kind: "validation", retryable: false, status: 422, ...problemInfo(p), ...(fields ? { fields } : {}) },
      };
    }
    case 500:
      return { ok: false, error: { kind: "internal", retryable: false, status: 500, ...problemInfo(problemOf(res.body)) } };
    default:
      return unexpected;
  }
}
