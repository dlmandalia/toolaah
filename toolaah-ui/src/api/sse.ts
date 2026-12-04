/**
 * Re-allot signal for one trade (M32, 04-lld/02-w2-wiring.md §3). Subscribes to the `reallot` SSE
 * event on `/v1/trades/{id}/events` and falls back to polling `GET /v1/trades/{id}` every 250 ms
 * while SSE is down, or when no event arrives within 2 s of a save. Reconnects and the resume header
 * are left to the browser's EventSource and the server's `retry: 2000`. There is no time cap on
 * the fallback poll here: the subscribing screen decides when to give up.
 */
import type { components, Trade } from "./gen";

/** One re-allot update, from either source. Same shape as the SSE `data` (`ReallotEvent`). */
export type ReallotUpdate = components["schemas"]["ReallotEvent"];

/** The fields of a trade the fallback poll needs. */
export type TradeReallot = Pick<Trade, "id" | "reallot_state" | "version">;

/**
 * Fetches one trade, injected by the caller (normally `GET /v1/trades/{id}` through the API client).
 * A rejection with `status` 404 or `code_num` 1003 (top level or under `problem`) means not found.
 */
export type TradeFetcher = (id: number) => Promise<TradeReallot>;

/** The part of `EventSource` this module uses, so tests can pass a mock. */
export interface EventSourceLike {
  readonly readyState: number;
  addEventListener(type: string, listener: (ev: MessageEvent | Event) => void): void;
  close(): void;
}

export type EventSourceFactory = (url: string) => EventSourceLike;

/** The trade is gone (404 / 1003). Polling stops and the stream is closed. */
export interface NotFoundError {
  kind: "not_found";
  trade_id: number;
  error: unknown;
}

/** An SSE `reallot` event whose `data` is not JSON or not a `ReallotEvent`. The subscription goes on. */
export interface BadEventError {
  kind: "bad_event";
  data: string;
}

/** Any other fetcher rejection. The poll is retried on the next tick. */
export interface PollFailedError {
  kind: "poll_failed";
  error: unknown;
}

export type ReallotError = NotFoundError | BadEventError | PollFailedError;

export interface ReallotOptions {
  tradeId: number;
  onUpdate: (update: ReallotUpdate) => void;
  onError: (error: ReallotError) => void;
  fetchTrade: TradeFetcher;
  /** Defaults to the global `EventSource`. */
  eventSource?: EventSourceFactory;
}

export interface ReallotSubscription {
  /** The caller saved the trade: poll if no `reallot` event arrives within 2 s. */
  notifySaved(): void;
  /** Closes the stream and stops every timer. No callback fires afterwards. Safe to call twice. */
  unsubscribe(): void;
}

const POLL_MS = 250;
const SILENCE_MS = 2000;
const OPEN = 1;
const NOT_FOUND_CODE = 1003;

export function subscribeReallot(opts: ReallotOptions): ReallotSubscription {
  const { tradeId, onUpdate, onError, fetchTrade } = opts;
  const open = opts.eventSource ?? ((url: string) => new EventSource(url));

  let ended = false;
  let last: ReallotUpdate | null = null;
  let pollTimer: ReturnType<typeof setInterval> | null = null;
  let silenceTimer: ReturnType<typeof setTimeout> | null = null;
  let inFlight = false;

  function deliver(update: ReallotUpdate): void {
    const stale = last !== null && update.version < last.version;
    const fresh =
      last === null ||
      update.version > last.version ||
      (update.version === last.version && last.reallot_state === "PENDING" && update.reallot_state === "DONE");
    if (fresh) {
      last = update;
      onUpdate(update);
    }
    // A repeated DONE still means re-allot is finished, so it stops polling too.
    if (!stale && update.reallot_state === "DONE") {
      clearSilence();
      stopPolling();
    }
  }

  function poll(): void {
    if (ended || pollTimer === null || inFlight) return;
    inFlight = true;
    fetchTrade(tradeId).then(
      (t) => {
        inFlight = false;
        if (ended) return;
        deliver({ trade_id: t.id, reallot_state: t.reallot_state, version: t.version });
      },
      (error: unknown) => {
        inFlight = false;
        if (ended) return;
        if (isNotFound(error)) {
          end();
          onError({ kind: "not_found", trade_id: tradeId, error });
        } else {
          onError({ kind: "poll_failed", error });
        }
      },
    );
  }

  function startPolling(): void {
    if (ended || pollTimer !== null) return;
    pollTimer = setInterval(poll, POLL_MS);
    poll();
  }

  function stopPolling(): void {
    if (pollTimer !== null) clearInterval(pollTimer);
    pollTimer = null;
  }

  function clearSilence(): void {
    if (silenceTimer !== null) clearTimeout(silenceTimer);
    silenceTimer = null;
  }

  function end(): void {
    if (ended) return;
    ended = true;
    stopPolling();
    clearSilence();
    clearTimeout(openCheck);
    source.close();
  }

  const source = open(`/v1/trades/${tradeId}/events`);
  source.addEventListener("reallot", (ev) => {
    if (ended) return;
    const data = (ev as MessageEvent).data;
    const update = parseUpdate(data);
    if (update === null) {
      onError({ kind: "bad_event", data: String(data) });
      return;
    }
    clearSilence();
    // An event over an open stream proves SSE is healthy again.
    if (source.readyState === OPEN) stopPolling();
    deliver(update);
  });
  source.addEventListener("error", () => {
    if (ended) return;
    clearTimeout(openCheck);
    startPolling();
  });
  // A stream that has not opened within one interval counts as down.
  const openCheck = setTimeout(() => {
    if (source.readyState !== OPEN) startPolling();
  }, POLL_MS);

  return {
    notifySaved() {
      if (ended) return;
      clearSilence();
      silenceTimer = setTimeout(() => {
        silenceTimer = null;
        startPolling();
      }, SILENCE_MS);
    },
    unsubscribe: end,
  };
}

function parseUpdate(data: unknown): ReallotUpdate | null {
  if (typeof data !== "string") return null;
  let v: unknown;
  try {
    v = JSON.parse(data);
  } catch {
    return null;
  }
  if (typeof v !== "object" || v === null) return null;
  const { trade_id, reallot_state, version } = v as Record<string, unknown>;
  if (!Number.isInteger(trade_id) || !Number.isInteger(version)) return null;
  if (reallot_state !== "PENDING" && reallot_state !== "DONE") return null;
  return { trade_id: trade_id as number, reallot_state, version: version as number };
}

function isNotFound(error: unknown): boolean {
  if (typeof error !== "object" || error === null) return false;
  const e = error as { status?: unknown; code_num?: unknown; problem?: { code_num?: unknown } };
  return e.status === 404 || e.code_num === NOT_FOUND_CODE || e.problem?.code_num === NOT_FOUND_CODE;
}
