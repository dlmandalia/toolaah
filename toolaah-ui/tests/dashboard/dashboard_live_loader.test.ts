import { afterEach, describe, expect, it, vi } from "vitest";
import { callDashboard, getDashboard } from "../../src/screens/dashboard";

type Call = { url: string; init: RequestInit };

function stub(answer: () => Promise<Response>): Call[] {
  const calls: Call[] = [];
  vi.stubGlobal("fetch", async (url: string, init: RequestInit) => {
    calls.push({ url, init });
    return answer();
  });
  return calls;
}

const respond = (status: number, body: string, type = "application/json") => async () =>
  new Response(body, { status, headers: { "Content-Type": type } });

const PROBLEM = {
  type: "urn:toolaah:err:DEADLINE",
  title: "DEADLINE",
  status: 504,
  code: "DEADLINE",
  code_num: 3005,
  trace_id: "t-1",
};

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("dashboard live loader (CR-207)", () => {
  it("GETs /v1/dashboard with limit and cursor and X-Source: ui", async () => {
    const calls = stub(respond(200, JSON.stringify({ items: [], next_cursor: null })));
    await getDashboard({ limit: 200 });
    await getDashboard({ cursor: "c 2&x", limit: 50 });
    expect(calls.map((c) => c.url)).toEqual(["/v1/dashboard?limit=200", "/v1/dashboard?limit=50&cursor=c+2%26x"]);
    for (const c of calls) {
      expect(c.init.method).toBe("GET");
      expect((c.init.headers as Record<string, string>)["X-Source"]).toBe("ui");
    }
  });

  it("ok maps to status and body", async () => {
    const body = { items: [], next_cursor: null };
    stub(respond(200, JSON.stringify(body)));
    expect(await getDashboard({ limit: 200 })).toEqual({ status: 200, body });
  });

  it("problem maps to status and the problem body", async () => {
    stub(respond(504, JSON.stringify(PROBLEM), "application/problem+json"));
    expect(await getDashboard({ limit: 200 })).toEqual({ status: 504, body: PROBLEM });
    expect(await callDashboard(getDashboard, { limit: 200 })).toEqual({
      ok: false,
      error: { kind: "PROBLEM", status: 504, code: "DEADLINE", trace_id: "t-1" },
    });
  });

  it("bad_response maps to status with no body", async () => {
    stub(respond(502, "<html>bad gateway</html>", "text/html"));
    expect(await getDashboard({ limit: 200 })).toEqual({ status: 502, body: undefined });
    expect(await callDashboard(getDashboard, { limit: 200 })).toEqual({
      ok: false,
      error: { kind: "UNEXPECTED_RESPONSE", status: 502 },
    });
  });

  it("in_progress maps to 202 with its body", async () => {
    const body = { state: "IN_PROGRESS", retry_after_ms: 100 };
    stub(respond(202, JSON.stringify(body)));
    expect(await getDashboard({ limit: 200 })).toEqual({ status: 202, body });
  });

  it("network throws, so callDashboard reports NETWORK", async () => {
    stub(() => Promise.reject(new TypeError("offline")));
    await expect(getDashboard({ limit: 200 })).rejects.toThrow("offline");
    expect(await callDashboard(getDashboard, { limit: 200 })).toEqual({ ok: false, error: { kind: "NETWORK" } });
  });

  it("uses the fetch stubbed after the module loaded", async () => {
    const first = stub(respond(200, JSON.stringify({ items: [], next_cursor: null })));
    await getDashboard({ limit: 200 });
    vi.unstubAllGlobals();
    const second = stub(respond(200, JSON.stringify({ items: [], next_cursor: null })));
    await getDashboard({ limit: 200 });
    expect(first).toHaveLength(1);
    expect(second).toHaveLength(1);
  });
});
