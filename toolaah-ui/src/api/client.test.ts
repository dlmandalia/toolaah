import { afterEach, describe, expect, it, vi } from "vitest";
import { createApiClient, type ApiResult, type Fetch } from "./client";
import { conflictAction, onVersionStale } from "./conflict";
import type { Problem, Trade, TradeCreate, TradePatch } from "./gen";

type Reply = (() => Response) | Error;

interface Call {
  url: string;
  method: string;
  headers: Headers;
  body: unknown;
}

/** A stubbed fetch that answers from a queue and records every request it gets. */
function mockServer(...replies: Reply[]) {
  const calls: Call[] = [];
  const fetch = vi.fn<Fetch>(async (url, init) => {
    calls.push({
      url,
      method: init.method ?? "GET",
      headers: new Headers(init.headers),
      body: typeof init.body === "string" ? JSON.parse(init.body) : undefined,
    });
    const reply = replies.shift();
    if (reply === undefined) throw new Error(`mock server: no reply queued for ${init.method} ${url}`);
    if (reply instanceof Error) throw reply;
    return reply();
  });
  return { fetch, calls };
}

function json(status: number, body: unknown, headers: Record<string, string> = {}): () => Response {
  const type = status >= 400 ? "application/problem+json" : "application/json";
  return () => new Response(JSON.stringify(body), { status, headers: { "Content-Type": type, ...headers } });
}

function problem(status: number, code: Problem["code"], code_num: number, extra: Partial<Problem> = {}): Problem {
  return { type: `urn:toolaah:err:${code}`, title: `${code} title`, status, code, code_num, trace_id: "tr-1", ...extra };
}

function trade(version: number, extra: Partial<Trade> = {}): Trade {
  return {
    id: 7,
    ref: "T-7",
    version,
    side: "buy",
    pricing_type: "FIXED_MCX",
    trade_type: "spot",
    counterparty_id: 1,
    commodity_id: 1,
    qty: { value: "10000000", unit_code: "g" },
    reallot_state: "DONE",
    premium_paise: "1500",
    mcx_paise: "7000000",
    ...extra,
  };
}

const create: TradeCreate = {
  side: "buy",
  pricing_type: "FIXED_MCX",
  trade_type: "spot",
  counterparty_id: 1,
  commodity_id: 1,
  qty: { value: "10000000", unit_code: "g" },
};

function expectProblem<T>(result: ApiResult<T>, code_num: number) {
  if (result.kind !== "problem") throw new Error(`expected a problem, got ${result.kind}`);
  expect(result.problem.code_num).toBe(code_num);
  return result;
}

afterEach(() => {
  vi.useRealTimers();
});

describe("AT-FR-1-a", () => {
  it("sends a POST and a PATCH through the wrapped client to the server, with no Authorization", async () => {
    const server = mockServer(
      json(201, trade(1), { ETag: "1" }),
      json(200, trade(2, { premium_paise: "1600" }), { ETag: "2" }),
    );
    const api = createApiClient(server.fetch);

    const created = await api.createTrade(create);
    const patched = await api.patchTrade(7, { premium_paise: "1600" });

    expect(created.kind).toBe("ok");
    expect(patched.kind).toBe("ok");
    expect(server.calls.map((c) => `${c.method} ${c.url}`)).toEqual(["POST /v1/trades", "PATCH /v1/trades/7"]);
    expect(server.calls[0].body).toEqual(create);
    expect(server.calls[1].body).toEqual({ premium_paise: "1600" });
    // The created trade's ETag is remembered for the trade, so the PATCH carries it.
    expect(server.calls[1].headers.get("If-Match")).toBe("1");
    for (const call of server.calls) expect(call.headers.has("Authorization")).toBe(false);
  });
});

describe("AT-FR-10-a", () => {
  it("does not retry a stale PATCH, then refetches, diffs and resends with the new ETag and a new key", async () => {
    const server = mockServer(
      json(200, trade(3), { ETag: "3" }),
      json(409, problem(409, "VERSION_STALE", 2001)),
      json(200, trade(4, { premium_paise: "1700" }), { ETag: "4" }),
      json(200, trade(5, { premium_paise: "1600", mcx_paise: "7100000" }), { ETag: "5" }),
    );
    const api = createApiClient(server.fetch);
    await api.getTrade(7);

    const patch: TradePatch = { premium_paise: "1600", mcx_paise: "7100000", side: "buy" };
    const stale = expectProblem(await api.patchTrade(7, patch), 2001);
    const stalePatches = server.calls.filter((c) => c.method === "PATCH");
    expect(stalePatches).toHaveLength(1);
    expect(stalePatches[0].headers.get("If-Match")).toBe("3");

    const conflict = await onVersionStale(api, stale, 7, patch);
    if (conflict.kind !== "conflict") throw new Error(`expected a conflict, got ${conflict.kind}`);
    expect(server.calls[2].method).toBe("GET");
    expect(server.calls[2].url).toBe("/v1/trades/7");
    // side already matches the server, so only the fields whose server value differs are listed.
    expect(conflict.fields).toEqual([
      { field: "premium_paise", mine: "1600", theirs: "1700" },
      { field: "mcx_paise", mine: "7100000", theirs: "7000000" },
    ]);
    // Nothing is sent until the caller resolves.
    expect(server.calls).toHaveLength(3);

    const resent = await conflict.resolve({ premium_paise: "mine", mcx_paise: "mine" });
    expect(resent.kind).toBe("ok");
    expect(server.calls).toHaveLength(4);
    const resend = server.calls[3];
    expect(resend.method).toBe("PATCH");
    expect(resend.body).toEqual(patch);
    expect(resend.headers.get("If-Match")).toBe("4");
    expect(resend.headers.get("Idempotency-Key")).toBeTruthy();
    expect(resend.headers.get("Idempotency-Key")).not.toBe(stalePatches[0].headers.get("Idempotency-Key"));
  });
});

describe("AT-FR-95-a", () => {
  it("marks every write (POST, PATCH, versioned action) with X-Source: ui", async () => {
    const server = mockServer(
      json(201, trade(1), { ETag: "1" }),
      json(200, trade(2), { ETag: "2" }),
      json(200, trade(3), { ETag: "3" }),
    );
    const api = createApiClient(server.fetch);

    await api.createTrade(create);
    await api.patchTrade(7, { premium_paise: "1600" });
    await api.fixTrade(7, { mcx_paise: "7000000" });

    expect(server.calls.map((c) => c.method)).toEqual(["POST", "PATCH", "POST"]);
    for (const call of server.calls) {
      expect(call.headers.get("X-Source")).toBe("ui");
      expect(call.headers.has("Authorization")).toBe(false);
      expect(call.headers.get("Idempotency-Key")).toBeTruthy();
    }
    // The versioned action uses the parent trade's last ETag.
    expect(server.calls[2].headers.get("If-Match")).toBe("2");
  });
});

describe("ui_api_client_409_smoke", () => {
  it("resolves a 2001 end to end, keeping theirs where the user picks it", async () => {
    const server = mockServer(
      json(200, trade(3), { ETag: "3" }),
      json(409, problem(409, "VERSION_STALE", 2001)),
      json(200, trade(4, { premium_paise: "1700", mcx_paise: "7200000" }), { ETag: "4" }),
      json(200, trade(5, { premium_paise: "1700", mcx_paise: "7100000" }), { ETag: "5" }),
      json(200, trade(6, { premium_paise: "1800", mcx_paise: "7100000" }), { ETag: "6" }),
    );
    const api = createApiClient(server.fetch);
    await api.getTrade(7);
    const patch: TradePatch = { premium_paise: "1600", mcx_paise: "7100000", promised_date: "2026-12-10" };
    const stale = expectProblem(await api.patchTrade(7, patch), 2001);

    const conflict = await onVersionStale(api, stale, 7, patch);
    if (conflict.kind !== "conflict") throw new Error(`expected a conflict, got ${conflict.kind}`);
    expect(conflict.trade.version).toBe(4);
    expect(conflict.fields).toEqual([
      { field: "premium_paise", mine: "1600", theirs: "1700" },
      { field: "mcx_paise", mine: "7100000", theirs: "7200000" },
      { field: "promised_date", mine: "2026-12-10", theirs: undefined },
    ]);

    const resent = await conflict.resolve({ premium_paise: "theirs", mcx_paise: "mine", promised_date: "mine" });
    if (resent.kind !== "ok") throw new Error(`expected ok, got ${resent.kind}`);
    expect(resent.body.version).toBe(5);
    expect(server.calls[3].body).toEqual({ premium_paise: "1700", mcx_paise: "7100000", promised_date: "2026-12-10" });
    expect(server.calls[3].headers.get("If-Match")).toBe("4");

    // The resend's ETag is remembered for the next save.
    await api.patchTrade(7, { premium_paise: "1800" });
    expect(server.calls).toHaveLength(5);
    expect(server.calls[4].headers.get("If-Match")).toBe("5");
  });

  it.each([
    [2002, "DUPLICATE_HELD", { ask_id: "ask-9" }, { action: "review_ask", ask_id: "ask-9" }],
    [2003, "BAR_ALLOCATED", {}, { action: "pick_other_bar" }],
    [2005, "RELEASED_LOCKED", {}, { action: "revise_edit" }],
  ] as const)("maps %i to its title and action with exactly one request", async (code_num, code, extra, want) => {
    const server = mockServer(json(409, problem(409, code, code_num, extra)));
    const api = createApiClient(server.fetch);

    const result = expectProblem(await api.createTrade(create), code_num);
    const action = conflictAction(result);

    expect(action).toEqual({ title: `${code} title`, ...want });
    await Promise.resolve();
    expect(server.calls).toHaveLength(1);
  });

  it("retries a 503 BUSY after retry_after_ms and stops after 2 retries", async () => {
    vi.useFakeTimers();
    const busy = json(503, problem(503, "BUSY", 3004, { retry_after_ms: 200 }));
    const server = mockServer(busy, busy, busy, json(201, trade(1)));
    const api = createApiClient(server.fetch);

    const pending = api.createTrade(create);
    await vi.advanceTimersByTimeAsync(0);
    expect(server.calls).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(199);
    expect(server.calls).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(server.calls).toHaveLength(2);
    await vi.advanceTimersByTimeAsync(200);
    expect(server.calls).toHaveLength(3);

    const result = await pending;
    expectProblem(result, 3004);
    expect(server.calls).toHaveLength(3);
    const keys = new Set(server.calls.map((c) => c.headers.get("Idempotency-Key")));
    expect(keys.size).toBe(1);
  });

  it("returns a BUSY that recovers on retry as a success", async () => {
    vi.useFakeTimers();
    const server = mockServer(json(503, problem(503, "BUSY", 3004, { retry_after_ms: 50 })), json(200, trade(2)));
    const api = createApiClient(server.fetch);

    const pending = api.getTrade(7);
    await vi.advanceTimersByTimeAsync(50);
    expect((await pending).kind).toBe("ok");
    expect(server.calls).toHaveLength(2);
  });

  it("retries a network error on a POST with the same Idempotency-Key", async () => {
    const server = mockServer(new TypeError("Failed to fetch"), json(201, trade(1), { ETag: "1" }));
    const api = createApiClient(server.fetch);

    const result = await api.createTrade(create);

    expect(result.kind).toBe("ok");
    expect(server.calls.length).toBeGreaterThanOrEqual(2);
    const key = server.calls[0].headers.get("Idempotency-Key");
    expect(key).toMatch(/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/);
    for (const call of server.calls) expect(call.headers.get("Idempotency-Key")).toBe(key);
  });

  it("returns a typed network error after 2 retries, and never retries a GET", async () => {
    const down = new TypeError("Failed to fetch");
    const post = mockServer(down, down, down);
    const postResult = await createApiClient(post.fetch).createTrade(create);
    expect(postResult.kind).toBe("network");
    expect(post.calls).toHaveLength(3);

    const get = mockServer(down);
    const getResult = await createApiClient(get.fetch).getTrade(7);
    expect(getResult.kind).toBe("network");
    expect(get.calls).toHaveLength(1);
    expect(get.calls[0].headers.has("Idempotency-Key")).toBe(false);
  });

  it("does not retry a 428 or a 3001 QUORUM_LOST", async () => {
    const server = mockServer(
      json(428, problem(428, "PRECONDITION_REQUIRED", 1006)),
      json(503, problem(503, "QUORUM_LOST", 3001, { retry_after_ms: 10 })),
    );
    const api = createApiClient(server.fetch);

    const missing = expectProblem(await api.patchTrade(7, { premium_paise: "1600" }), 1006);
    expect(missing.status).toBe(428);
    expect(server.calls).toHaveLength(1);
    // No ETag is known for this trade yet, so none is invented.
    expect(server.calls[0].headers.has("If-Match")).toBe(false);

    const quorum = expectProblem(await api.createTrade(create), 3001);
    expect(quorum.status).toBe(503);
    expect(quorum.problem.retry_after_ms).toBe(10);
    expect(quorum.problem.trace_id).toBe("tr-1");
    expect(server.calls).toHaveLength(2);
  });

  it("returns a 202 IN_PROGRESS and a replayed 200 as typed results", async () => {
    const server = mockServer(
      json(202, { state: "IN_PROGRESS" }),
      json(200, trade(1), { ETag: "1", "Idempotent-Replay": "true" }),
      json(201, trade(1), { ETag: "1" }),
    );
    const api = createApiClient(server.fetch);

    const inProgress = await api.createTrade(create);
    expect(inProgress).toEqual({ kind: "in_progress", status: 202, body: { state: "IN_PROGRESS" } });

    const replay = await api.createTrade(create);
    if (replay.kind !== "ok") throw new Error(`expected ok, got ${replay.kind}`);
    expect(replay.replay).toBe(true);
    expect(replay.body.id).toBe(7);
    expect(replay.etag).toBe("1");

    const first = await api.createTrade(create);
    if (first.kind !== "ok") throw new Error(`expected ok, got ${first.kind}`);
    expect(first.replay).toBe(false);
    expect(server.calls).toHaveLength(3);
  });
});
