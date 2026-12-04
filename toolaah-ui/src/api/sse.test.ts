import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  subscribeReallot,
  type EventSourceLike,
  type ReallotError,
  type ReallotSubscription,
  type ReallotUpdate,
  type TradeFetcher,
  type TradeReallot,
} from "./sse";

const CONNECTING = 0;
const OPEN = 1;
const CLOSED = 2;

type Listener = (ev: MessageEvent | Event) => void;

/** A hand-written EventSource: records its URL and listeners, and emits only when a test says so. */
class MockEventSource implements EventSourceLike {
  readyState = CONNECTING;
  readonly listeners = new Map<string, Listener[]>();
  readonly close = vi.fn(() => {
    this.readyState = CLOSED;
  });

  constructor(readonly url: string) {}

  addEventListener(type: string, listener: Listener): void {
    this.listeners.set(type, [...(this.listeners.get(type) ?? []), listener]);
  }

  private emit(type: string, ev: MessageEvent | Event): void {
    for (const listener of this.listeners.get(type) ?? []) listener(ev);
  }

  open(): void {
    this.readyState = OPEN;
    this.emit("open", new Event("open"));
  }

  error(): void {
    this.readyState = CONNECTING;
    this.emit("error", new Event("error"));
  }

  reallot(data: string): void {
    this.emit("reallot", new MessageEvent("reallot", { data }));
  }

  update(u: ReallotUpdate): void {
    this.reallot(JSON.stringify(u));
  }
}

const TRADE = 7;

function upd(version: number, reallot_state: ReallotUpdate["reallot_state"]): ReallotUpdate {
  return { trade_id: TRADE, reallot_state, version };
}

function trade(version: number, reallot_state: TradeReallot["reallot_state"]): TradeReallot {
  return { id: TRADE, reallot_state, version };
}

interface Harness {
  sub: ReallotSubscription;
  es: MockEventSource;
  sources: MockEventSource[];
  fetcher: ReturnType<typeof vi.fn<TradeFetcher>>;
  updates: ReallotUpdate[];
  errors: ReallotError[];
}

/** Subscribes with a mock EventSource and a fetcher that answers `answer()` each call. */
function start(answer: () => Promise<TradeReallot> = () => Promise.resolve(trade(1, "PENDING"))): Harness {
  const sources: MockEventSource[] = [];
  const fetcher = vi.fn<TradeFetcher>(() => answer());
  const updates: ReallotUpdate[] = [];
  const errors: ReallotError[] = [];
  const sub = subscribeReallot({
    tradeId: TRADE,
    onUpdate: (u) => updates.push(u),
    onError: (e) => errors.push(e),
    fetchTrade: fetcher,
    eventSource: (url) => {
      const es = new MockEventSource(url);
      sources.push(es);
      return es;
    },
  });
  return { sub, es: sources[0], sources, fetcher, updates, errors };
}

/** Subscribes and opens the stream right away, as a healthy server would. */
function startOpen(answer?: () => Promise<TradeReallot>): Harness {
  const h = start(answer);
  h.es.open();
  return h;
}

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

describe("AT-NFR-2-a: re-allot reaches the caller within budget", () => {
  it("delivers an SSE reallot DONE synchronously, before any timer advance", () => {
    const h = startOpen();
    h.es.update(upd(2, "DONE"));
    expect(h.updates).toEqual([upd(2, "DONE")]);
    h.sub.unsubscribe();
  });

  it("with SSE in error, delivers DONE within 250 ms of the server switching to DONE", async () => {
    let state: TradeReallot = trade(2, "PENDING");
    const h = start(() => Promise.resolve(state));
    h.es.error();
    await vi.advanceTimersByTimeAsync(600);
    expect(h.updates).toEqual([upd(2, "PENDING")]);

    state = trade(2, "DONE");
    await vi.advanceTimersByTimeAsync(250);
    expect(h.updates).toEqual([upd(2, "PENDING"), upd(2, "DONE")]);
    h.sub.unsubscribe();
  });
});

describe("AT-FR-22-a: a save's re-allot arrives in order, once each", () => {
  it("delivers PENDING v2 then DONE v2 once each, even when DONE v2 is replayed", () => {
    const h = startOpen();
    h.sub.notifySaved();
    h.es.update(upd(2, "PENDING"));
    h.es.update(upd(2, "DONE"));
    h.es.update(upd(2, "DONE"));
    expect(h.updates).toEqual([upd(2, "PENDING"), upd(2, "DONE")]);
    expect(h.fetcher).not.toHaveBeenCalled();
    h.sub.unsubscribe();
  });
});

describe("ui_sse_poll_fallback_smoke", () => {
  it("(a) SSE open, no save: never polls in 5 s", async () => {
    const h = startOpen();
    await vi.advanceTimersByTimeAsync(5000);
    expect(h.fetcher).not.toHaveBeenCalled();
    h.sub.unsubscribe();
  });

  it("(b) SSE error: polls at a 250 ms cadence", async () => {
    const h = startOpen();
    h.es.error();
    await vi.advanceTimersByTimeAsync(0);
    const first = h.fetcher.mock.calls.length;
    expect(first).toBe(1);
    await vi.advanceTimersByTimeAsync(1000);
    expect(h.fetcher.mock.calls.length - first).toBe(4);
    expect(h.fetcher).toHaveBeenCalledWith(TRADE);
    h.sub.unsubscribe();
  });

  it("(b) a stream that never opens is polled within one interval", async () => {
    const h = start();
    await vi.advanceTimersByTimeAsync(250);
    expect(h.fetcher).toHaveBeenCalledTimes(1);
    h.sub.unsubscribe();
  });

  it("(c) SSE open, save, no event: no poll before 2 s, then every 250 ms", async () => {
    const h = startOpen();
    h.sub.notifySaved();
    await vi.advanceTimersByTimeAsync(1999);
    expect(h.fetcher).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(h.fetcher).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(250);
    expect(h.fetcher).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(500);
    expect(h.fetcher).toHaveBeenCalledTimes(4);
    h.sub.unsubscribe();
  });

  it("(c) an event within 2 s of the save cancels the silence watch", async () => {
    const h = startOpen();
    h.sub.notifySaved();
    await vi.advanceTimersByTimeAsync(1000);
    h.es.update(upd(2, "PENDING"));
    await vi.advanceTimersByTimeAsync(3000);
    expect(h.fetcher).not.toHaveBeenCalled();
    h.sub.unsubscribe();
  });

  it("(c) a poll never starts while one is in flight", async () => {
    let release: (t: TradeReallot) => void = () => {};
    const h = start(() => new Promise<TradeReallot>((resolve) => (release = resolve)));
    h.es.error();
    await vi.advanceTimersByTimeAsync(1000);
    expect(h.fetcher).toHaveBeenCalledTimes(1);
    release(trade(2, "PENDING"));
    await vi.advanceTimersByTimeAsync(250);
    expect(h.fetcher).toHaveBeenCalledTimes(2);
    h.sub.unsubscribe();
  });

  it("(d) a poll returning DONE stops polling", async () => {
    const h = startOpen(() => Promise.resolve(trade(2, "DONE")));
    h.sub.notifySaved();
    await vi.advanceTimersByTimeAsync(2000);
    expect(h.fetcher).toHaveBeenCalledTimes(1);
    expect(h.updates).toEqual([upd(2, "DONE")]);
    await vi.advanceTimersByTimeAsync(2000);
    expect(h.fetcher).toHaveBeenCalledTimes(1);
    expect(vi.getTimerCount()).toBe(0);

    // A later save starts the silence watch again.
    h.sub.notifySaved();
    await vi.advanceTimersByTimeAsync(2000);
    expect(h.fetcher).toHaveBeenCalledTimes(2);
    h.sub.unsubscribe();
  });

  it("(d) a DONE over SSE stops polling started by an error", async () => {
    const h = start();
    h.es.error();
    await vi.advanceTimersByTimeAsync(500);
    const calls = h.fetcher.mock.calls.length;
    h.es.open();
    h.es.update(upd(2, "DONE"));
    await vi.advanceTimersByTimeAsync(2000);
    expect(h.fetcher.mock.calls.length).toBe(calls);
    h.sub.unsubscribe();
  });

  it("(e) SSE errors, then opens and delivers an event: polling stops; a later error polls again", async () => {
    const h = startOpen();
    h.es.error();
    await vi.advanceTimersByTimeAsync(500);
    expect(h.fetcher).toHaveBeenCalledTimes(3);

    // An open alone does not prove events flow.
    h.es.open();
    await vi.advanceTimersByTimeAsync(250);
    expect(h.fetcher).toHaveBeenCalledTimes(4);

    h.es.update(upd(2, "PENDING"));
    await vi.advanceTimersByTimeAsync(2000);
    expect(h.fetcher).toHaveBeenCalledTimes(4);

    h.es.error();
    await vi.advanceTimersByTimeAsync(0);
    expect(h.fetcher).toHaveBeenCalledTimes(5);
    h.sub.unsubscribe();
  });

  it("(f) replayed, older and racing updates are not delivered twice or out of order", async () => {
    let state: TradeReallot = trade(3, "PENDING");
    const h = start(() => Promise.resolve(state));
    h.es.error();
    await vi.advanceTimersByTimeAsync(0);
    expect(h.updates).toEqual([upd(3, "PENDING")]);

    h.es.open();
    h.es.update(upd(2, "DONE"));
    h.es.update(upd(3, "PENDING"));
    h.es.update(upd(3, "DONE"));
    h.es.update(upd(3, "PENDING"));
    expect(h.updates).toEqual([upd(3, "PENDING"), upd(3, "DONE")]);

    // A poll racing the SSE DONE returns the same DONE: not delivered again.
    state = trade(3, "DONE");
    h.es.error();
    await vi.advanceTimersByTimeAsync(0);
    expect(h.fetcher).toHaveBeenCalledTimes(2);
    expect(h.updates).toEqual([upd(3, "PENDING"), upd(3, "DONE")]);
    // The duplicate DONE still ends this round of polling.
    await vi.advanceTimersByTimeAsync(1000);
    expect(h.fetcher).toHaveBeenCalledTimes(2);

    h.es.open();
    h.es.update(upd(4, "PENDING"));
    h.es.update(upd(3, "DONE"));
    expect(h.updates).toEqual([upd(3, "PENDING"), upd(3, "DONE"), upd(4, "PENDING")]);
    h.sub.unsubscribe();
  });

  it("(g) unsubscribe closes the stream, clears every timer and ignores a fetch in flight", async () => {
    let release: (t: TradeReallot) => void = () => {};
    const h = start(() => new Promise<TradeReallot>((resolve) => (release = resolve)));
    h.sub.notifySaved();
    h.es.error();
    await vi.advanceTimersByTimeAsync(0);
    expect(h.fetcher).toHaveBeenCalledTimes(1);

    h.sub.unsubscribe();
    expect(h.es.close).toHaveBeenCalledTimes(1);
    expect(vi.getTimerCount()).toBe(0);

    release(trade(2, "DONE"));
    h.es.update(upd(3, "DONE"));
    h.es.error();
    h.sub.notifySaved();
    await vi.advanceTimersByTimeAsync(5000);
    expect(h.updates).toEqual([]);
    expect(h.errors).toEqual([]);
    expect(h.fetcher).toHaveBeenCalledTimes(1);

    h.sub.unsubscribe();
    expect(vi.getTimerCount()).toBe(0);
  });

  it("(h) a fetcher 404 / code 1003 gives not_found and stops polling", async () => {
    const notFound = { kind: "problem", status: 404, problem: { code: "NOT_FOUND", code_num: 1003 } };
    const h = start(() => Promise.reject(notFound));
    h.es.error();
    await vi.advanceTimersByTimeAsync(0);
    expect(h.errors).toEqual([{ kind: "not_found", trade_id: TRADE, error: notFound }]);
    expect(h.es.close).toHaveBeenCalled();
    expect(vi.getTimerCount()).toBe(0);

    h.es.error();
    h.sub.notifySaved();
    await vi.advanceTimersByTimeAsync(3000);
    expect(h.fetcher).toHaveBeenCalledTimes(1);
    expect(h.errors).toHaveLength(1);
  });

  it("(h) a code 1003 without a status is not_found too", async () => {
    const h = start(() => Promise.reject({ code_num: 1003 }));
    h.es.error();
    await vi.advanceTimersByTimeAsync(0);
    expect(h.errors.map((e) => e.kind)).toEqual(["not_found"]);
  });

  it("(h) any other fetcher rejection is poll_failed and retried on the next tick", async () => {
    let fail = true;
    const boom = new Error("503");
    const h = start(() => (fail ? Promise.reject(boom) : Promise.resolve(trade(2, "DONE"))));
    h.es.error();
    await vi.advanceTimersByTimeAsync(0);
    expect(h.errors).toEqual([{ kind: "poll_failed", error: boom }]);
    fail = false;
    await vi.advanceTimersByTimeAsync(250);
    expect(h.fetcher).toHaveBeenCalledTimes(2);
    expect(h.updates).toEqual([upd(2, "DONE")]);
  });

  it("(i) malformed data gives bad_event and the subscription keeps working", () => {
    const h = startOpen();
    h.es.reallot("not json");
    h.es.reallot(JSON.stringify({ trade_id: TRADE, reallot_state: "DONE" }));
    h.es.reallot(JSON.stringify({ trade_id: TRADE, reallot_state: "LATER", version: 2 }));
    expect(h.errors).toEqual([
      { kind: "bad_event", data: "not json" },
      { kind: "bad_event", data: JSON.stringify({ trade_id: TRADE, reallot_state: "DONE" }) },
      { kind: "bad_event", data: JSON.stringify({ trade_id: TRADE, reallot_state: "LATER", version: 2 }) },
    ]);
    expect(h.updates).toEqual([]);

    h.es.update(upd(2, "DONE"));
    expect(h.updates).toEqual([upd(2, "DONE")]);
    h.sub.unsubscribe();
  });

  it("(j) opens /v1/trades/{id}/events, listens for reallot, and never sets Last-Event-ID", () => {
    const h = start();
    expect(h.sources).toHaveLength(1);
    expect(h.es.url).toBe(`/v1/trades/${TRADE}/events`);
    expect(h.es.listeners.has("reallot")).toBe(true);
    expect(h.es.listeners.has("message")).toBe(false);
    h.sub.unsubscribe();

    const source = readFileSync(join(import.meta.dirname, "sse.ts"), "utf8");
    const code = source
      .split("\n")
      .filter((line) => !/^\s*(\/\/|\/\*|\*)/.test(line))
      .join("\n");
    expect(code).not.toContain("Last-Event-ID");
    expect(code).not.toMatch(/\bretry\b/);
  });
});
