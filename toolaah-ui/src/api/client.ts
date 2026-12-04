/**
 * UI API client (M32, 04-lld/02-w2-wiring.md §3). Every core call goes through here, typed by the
 * generated OpenAPI schema in `./gen`. Adds `X-Source: ui`, an `Idempotency-Key` per user action on
 * POST/PATCH, and `If-Match` from the last `ETag` seen for the resource. Retries only 503 BUSY (after
 * `retry_after_ms`) and network errors on keyed requests, at most 2 times. Never sends a token.
 */
import type { components, operations, paths, Problem, Trade, TradeCreate, TradePatch } from "./gen";

/** The fetch function the client sends through: the platform `fetch`, or a stub in tests. */
export type Fetch = (url: string, init: RequestInit) => Promise<Response>;

export type InProgress = components["schemas"]["InProgress"];

/** A 2xx. `replay` is true when the server answered a repeated key with the stored first body. */
export interface ApiOk<T> {
  kind: "ok";
  status: number;
  body: T;
  etag: string | null;
  replay: boolean;
}

/** A 202 `IN_PROGRESS`: the same key is still in lease on the server. Not an error. */
export interface ApiInProgress {
  kind: "in_progress";
  status: 202;
  body: InProgress;
}

/** A non-2xx with a problem+json body. */
export interface ProblemError {
  kind: "problem";
  status: number;
  problem: Problem;
}

/** A response the contract does not describe: a non-2xx without a problem body, or a body that is not JSON. */
export interface BadResponseError {
  kind: "bad_response";
  status: number;
}

/** No HTTP response at all (fetch rejected), not retried or out of retries. */
export interface NetworkError {
  kind: "network";
  error: unknown;
}

export type ApiError = ProblemError | BadResponseError | NetworkError;
export type ApiResult<T> = ApiOk<T> | ApiInProgress | ApiError;

type Method = "get" | "post" | "patch";
type PathWith<M extends Method> = { [P in keyof paths]: paths[P] extends Record<M, object> ? P : never }[keyof paths];
type Op<P extends keyof paths, M extends Method> = paths[P] extends Record<M, infer O> ? O : never;
type Json<R> = R extends { content: { "application/json": infer B } } ? B : never;

/** The path parameters of an operation (`{}` when it has none). */
export type PathParams<O> = O extends { parameters: { path: infer X } } ? X : Record<string, never>;
/** The JSON request body of an operation. */
export type RequestBody<O> = O extends { requestBody?: infer R } ? Json<NonNullable<R>> : never;
/** The 200 / 201 JSON body of an operation. */
export type OkBody<O> = O extends { responses: infer R }
  ? { [S in keyof R]: S extends 200 | 201 ? Json<R[S]> : never }[keyof R]
  : never;

type TradeAction = "fixTrade" | "cancelTrade" | "sideFixTrade" | "setTradePremium";
type ActionBody<A extends TradeAction> = RequestBody<operations[A]>;

export interface ApiClient {
  /** GET a path. No key, never retried on a network error. */
  get<P extends PathWith<"get">>(path: P, params: PathParams<Op<P, "get">>): Promise<ApiResult<OkBody<Op<P, "get">>>>;
  /**
   * POST a path as one user action. `versionOf` names the resource (for example `/trades/7`) whose
   * last ETag goes in `If-Match`, for versioned actions; the response's ETag is recorded for it too.
   */
  post<P extends PathWith<"post">>(
    path: P,
    params: PathParams<Op<P, "post">>,
    body: RequestBody<Op<P, "post">>,
    versionOf?: string,
  ): Promise<ApiResult<OkBody<Op<P, "post">>>>;
  /** PATCH a path as one user action, with `If-Match` from the last ETag recorded for that path. */
  patch<P extends PathWith<"patch">>(
    path: P,
    params: PathParams<Op<P, "patch">>,
    body: RequestBody<Op<P, "patch">>,
  ): Promise<ApiResult<OkBody<Op<P, "patch">>>>;

  getTrade(id: number): Promise<ApiResult<Trade>>;
  createTrade(body: TradeCreate): Promise<ApiResult<Trade>>;
  patchTrade(id: number, patch: TradePatch): Promise<ApiResult<Trade>>;
  fixTrade(id: number, body: ActionBody<"fixTrade">): Promise<ApiResult<Trade>>;
  cancelTrade(id: number, body: ActionBody<"cancelTrade">): Promise<ApiResult<Trade>>;
  sideFixTrade(id: number, body: ActionBody<"sideFixTrade">): Promise<ApiResult<Trade>>;
  setTradePremium(id: number, body: ActionBody<"setTradePremium">): Promise<ApiResult<Trade>>;
}

/** Base path from `servers` in contracts/openapi/core-v1.yaml. */
const BASE = "/v1";
/** At most 2 retries per user action (3 attempts). */
const MAX_ATTEMPTS = 3;

/** The resource key a trade's ETag is recorded under; its versioned actions share it. */
export function tradeKey(id: number): string {
  return `/trades/${id}`;
}

function render(path: string, params: unknown): string {
  const values = params as Record<string, string | number>;
  return path.replace(/\{(\w+)\}/g, (_, name: string) => encodeURIComponent(String(values[name])));
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function isProblem(body: unknown): body is Problem {
  if (typeof body !== "object" || body === null) return false;
  const p = body as Record<string, unknown>;
  return typeof p.code === "string" && typeof p.code_num === "number" && typeof p.title === "string";
}

async function readBody(response: Response): Promise<{ ok: true; body: unknown } | { ok: false }> {
  const text = await response.text();
  if (text === "") return { ok: true, body: undefined };
  try {
    return { ok: true, body: JSON.parse(text) };
  } catch {
    return { ok: false };
  }
}

/**
 * Creates the client. `fetchFn` is the transport every request is sent through; the app passes the
 * platform `fetch`, tests pass a stub. ETags are remembered per client instance.
 */
export function createApiClient(fetchFn: Fetch): ApiClient {
  const etags = new Map<string, string>();

  async function send<T>(
    method: "GET" | "POST" | "PATCH",
    path: string,
    body: unknown,
    versionOf: string | null,
  ): Promise<ApiResult<T>> {
    const headers: Record<string, string> = { "X-Source": "ui" };
    if (method !== "GET") {
      // One key per user action; every retry below reuses it.
      headers["Idempotency-Key"] = crypto.randomUUID();
      headers["Content-Type"] = "application/json";
    }
    if (versionOf !== null) {
      const etag = etags.get(versionOf);
      if (etag !== undefined) headers["If-Match"] = etag;
    }
    const init: RequestInit = { method, headers, body: body === undefined ? undefined : JSON.stringify(body) };
    const etagKey = versionOf ?? path;

    for (let attempt = 1; ; attempt++) {
      let response: Response;
      try {
        response = await fetchFn(BASE + path, init);
      } catch (error) {
        if (method !== "GET" && attempt < MAX_ATTEMPTS) continue;
        return { kind: "network", error };
      }

      const etag = response.headers.get("ETag");
      if (etag !== null) etags.set(etagKey, etag);
      const read = await readBody(response);
      if (!read.ok) return { kind: "bad_response", status: response.status };

      if (response.ok) {
        const parsed = read.body as { state?: unknown } | undefined;
        if (response.status === 202 && parsed?.state === "IN_PROGRESS") {
          return { kind: "in_progress", status: 202, body: parsed as InProgress };
        }
        const replay = response.headers.get("Idempotent-Replay") === "true";
        return { kind: "ok", status: response.status, body: read.body as T, etag, replay };
      }

      if (!isProblem(read.body)) return { kind: "bad_response", status: response.status };
      const problem = read.body;
      if (
        response.status === 503 &&
        problem.code === "BUSY" &&
        typeof problem.retry_after_ms === "number" &&
        attempt < MAX_ATTEMPTS
      ) {
        await sleep(problem.retry_after_ms);
        continue;
      }
      return { kind: "problem", status: response.status, problem };
    }
  }

  const client: ApiClient = {
    get: (path, params) => send("GET", render(path, params), undefined, null),
    post: (path, params, body, versionOf) => send("POST", render(path, params), body, versionOf ?? null),
    patch: (path, params, body) => {
      const rendered = render(path, params);
      return send("PATCH", rendered, body, rendered);
    },

    getTrade: (id) => client.get("/trades/{id}", { id }),
    createTrade: async (body) => {
      const result = await client.post("/trades", {}, body);
      if (result.kind === "ok" && result.etag !== null) etags.set(tradeKey(result.body.id), result.etag);
      return result;
    },
    patchTrade: (id, patch) => client.patch("/trades/{id}", { id }, patch),
    fixTrade: (id, body) => client.post("/trades/{id}/fix", { id }, body, tradeKey(id)),
    cancelTrade: (id, body) => client.post("/trades/{id}/cancel", { id }, body, tradeKey(id)),
    sideFixTrade: (id, body) => client.post("/trades/{id}/side-fix", { id }, body, tradeKey(id)),
    setTradePremium: (id, body) => client.post("/trades/{id}/premium", { id }, body, tradeKey(id)),
  };
  return client;
}
