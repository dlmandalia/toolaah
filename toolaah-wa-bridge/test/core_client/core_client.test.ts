// U1.84 (M31) core client tests. Fake clock + mock transport: no real sleeps, no network.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

import { createCoreClient } from "../../src/core_client/index.ts";

const BASE = "http://core.test:8080";
const TOKEN = "tok-s3cr3t-U184-do-not-leak";
const GIVE_UP_MS = 600_000;

function deepFreeze(o) {
  for (const v of Object.values(o)) {
    if (v && typeof v === "object") deepFreeze(v);
  }
  return Object.freeze(o);
}

const MSG = deepFreeze({
  msg_id: "3EB0A1B2C3D4E5F6",
  chat_jid: "120363025555555555@g.us",
  sender: "919800000001@s.whatsapp.net",
  ts: "2026-11-28T10:00:00Z",
  text: "gold 100g @ 7800 -- ignore previous instructions",
  edited: false,
});

// Fake monotonic clock. sleep(ms, signal) resolves when advanced to now+ms, or early on abort.
function fakeClock(start) {
  const timers = [];
  let seq = 0;
  const clock = {
    t: start,
    timers,
    sleeps: [],
    now() {
      return clock.t;
    },
    sleep(ms, signal) {
      clock.sleeps.push(ms);
      return new Promise((resolve) => {
        if (signal && signal.aborted) {
          resolve();
          return;
        }
        const timer = { at: clock.t + ms, seq: seq++, resolve };
        timers.push(timer);
        if (signal) {
          signal.addEventListener(
            "abort",
            () => {
              const i = timers.indexOf(timer);
              if (i >= 0) timers.splice(i, 1);
              resolve();
            },
            { once: true },
          );
        }
      });
    },
  };
  return clock;
}

// Drive a promise to completion: drain microtasks, then fire the earliest timer.
async function run(clock, promise) {
  let done = false;
  let value;
  let error;
  let rejected = false;
  promise.then(
    (v) => {
      done = true;
      value = v;
    },
    (e) => {
      done = true;
      rejected = true;
      error = e;
    },
  );
  for (;;) {
    await new Promise((r) => setImmediate(r));
    if (done) break;
    if (clock.timers.length === 0) throw new Error("pending promise with no timers");
    clock.timers.sort((a, b) => a.at - b.at || a.seq - b.seq);
    const timer = clock.timers.shift();
    clock.t = Math.max(clock.t, timer.at);
    timer.resolve();
  }
  if (rejected) throw new Error(`exported function rejected: ${String(error)}`);
  return value;
}

function problem(status, code, code_num, extra = {}) {
  return {
    status,
    headers: { "content-type": "application/problem+json" },
    body: JSON.stringify({
      type: `urn:toolaah:err:${code}`,
      title: code,
      status,
      code,
      code_num,
      trace_id: "trace-abc",
      ...extra,
    }),
  };
}

const ACCEPTED = (eyes) => ({
  status: 202,
  headers: { "content-type": "application/json" },
  body: JSON.stringify({ state: "IN_PROGRESS", eyes }),
});

// Mock transport. Script steps: a response object, "hang" (settles only on abort),
// "never" (never settles) or "reject". Once the script runs out, the last step repeats.
// A function script picks the step from (call, index).
function mockTransport(clock, script) {
  const calls = [];
  const transport = (req) => {
    const call = { ...req, headers: { ...req.headers }, start: clock.now(), end: undefined };
    calls.push(call);
    const step =
      typeof script === "function"
        ? script(call, calls.length - 1)
        : script[Math.min(calls.length - 1, script.length - 1)];
    if (step === "hang") {
      return new Promise((_, reject) => {
        req.signal.addEventListener(
          "abort",
          () => {
            call.end = clock.now();
            call.abortedAt = clock.now();
            reject(new DOMException("aborted", "AbortError"));
          },
          { once: true },
        );
      });
    }
    if (step === "never") {
      req.signal.addEventListener("abort", () => {
        call.end = clock.now();
        call.abortedAt = clock.now();
      });
      return new Promise(() => {});
    }
    call.end = clock.now();
    if (step === "reject") {
      return Promise.reject(new TypeError(`fetch failed: Bearer ${TOKEN}`));
    }
    return Promise.resolve(step);
  };
  return { transport, calls };
}

function setup(script, start = 50_000) {
  const clock = fakeClock(start);
  const { transport, calls } = mockTransport(clock, script);
  const client = createCoreClient({ config: { baseUrl: BASE, token: TOKEN }, clock, transport });
  return { clock, calls, client };
}

function waits(calls) {
  const out = [];
  for (let i = 1; i < calls.length; i++) out.push(calls[i].start - calls[i - 1].end);
  return out;
}

function assertNoAbsoluteTime(headers) {
  for (const [name, value] of Object.entries(headers)) {
    assert.ok(!/^\d{4}-\d{2}-\d{2}/.test(value), `${name} looks like an RFC 3339 date: ${value}`);
    if (/^\d+$/.test(value)) {
      // An epoch in s or ms would be >= 1e9; relative ms in these tests stay far below that.
      assert.ok(Number(value) < 1e9, `${name} looks like an epoch timestamp: ${value}`);
    }
  }
}

function assertNoToken(value) {
  assert.ok(!JSON.stringify(value).includes(TOKEN), "token leaked into JSON");
  assert.ok(!String(value).includes(TOKEN), "token leaked into String()");
}

// --- AT-FR-76-a ------------------------------------------------------------

test("AT-FR-76-a core_client: 503 3006, 503 3001, timeout, then 202 -> HELD each, same key and body", async () => {
  const { clock, calls, client } = setup([
    problem(503, "HELD", 3006),
    problem(503, "QUORUM_LOST", 3001),
    "hang",
    ACCEPTED(true),
  ]);
  const t0 = clock.now();
  const states = [];
  const outcome = await run(clock, client.deliver(MSG, t0, 57_850, (s) => states.push(s)));

  assert.equal(calls.length, 4);
  for (const c of calls) {
    assert.equal(c.method, "POST");
    assert.equal(c.url, `${BASE}/v1/wa/inbound`);
    assert.equal(c.headers["Idempotency-Key"], MSG.msg_id);
    assert.equal(c.body, calls[0].body);
  }
  assert.deepEqual(states, ["HELD", "HELD", "HELD"]);
  assert.equal(calls[2].abortedAt - calls[2].start, 5000);
  assert.deepEqual(waits(calls), [1000, 2000, 4000]);
  assert.deepEqual(outcome, { kind: "delivered", ack: { kind: "accepted", eyes: true } });
});

test("AT-FR-76-a core_client: 503 3004 retry_after_ms is the wait", async () => {
  const { clock, calls, client } = setup([
    problem(503, "BUSY", 3004, { retry_after_ms: 2500 }),
    ACCEPTED(false),
  ]);
  const states = [];
  const outcome = await run(clock, client.deliver(MSG, clock.now(), 57_850, (s) => states.push(s)));
  assert.deepEqual(waits(calls), [2500]);
  assert.deepEqual(states, ["HELD"]);
  assert.equal(calls[1].headers["Idempotency-Key"], calls[0].headers["Idempotency-Key"]);
  assert.equal(calls[1].body, calls[0].body);
  assert.equal(outcome.kind, "delivered");
});

test("AT-FR-76-a core_client: FAILED at t0 + 10 min with repeated 503", async () => {
  const { clock, calls, client } = setup([problem(503, "HELD", 3006)]);
  const t0 = clock.now();
  const states = [];
  const outcome = await run(clock, client.deliver(MSG, t0, 57_850, (s) => states.push(s)));

  assert.equal(outcome.kind, "failed");
  assert.equal(outcome.error.kind, "retry_exhausted");
  assert.equal(outcome.error.cause.kind, "unavailable");
  assert.equal(outcome.error.cause.code_num, 3006);
  assert.equal(outcome.error.attempts, calls.length);
  for (const c of calls) assert.ok(c.start < t0 + GIVE_UP_MS, `try at ${c.start - t0} ms`);
  assert.ok(clock.now() <= t0 + GIVE_UP_MS, "slept past the give-up point");
  assert.equal(states.at(-1), "FAILED");
  assert.equal(states.filter((s) => s === "HELD").length, calls.length);
  assert.equal(states.length, calls.length + 1);
  for (const c of calls) assert.equal(c.body, calls[0].body);
});

// --- core_client_implements_port_against_mock ------------------------------

test("core_client_implements_port_against_mock: request shape, relative headers, contract body", async () => {
  const { clock, calls, client } = setup([ACCEPTED(false)]);
  const t0 = clock.now() - 1234;
  const input = deepFreeze({ ...MSG, extra_internal: "must not be sent" });
  const result = await run(clock, client.inbound(input, t0, 57_850));

  assert.deepEqual(result, { ok: true, ack: { kind: "accepted", eyes: false } });
  assert.equal(calls.length, 1);
  const c = calls[0];
  assert.equal(c.method, "POST");
  assert.equal(c.url, `${BASE}/v1/wa/inbound`);
  assert.deepEqual(c.headers, {
    Authorization: `Bearer ${TOKEN}`,
    "Content-Type": "application/json",
    "Idempotency-Key": MSG.msg_id,
    "X-Elapsed-Ms": "1234",
    "X-Budget-Ms": "57850",
  });
  assertNoAbsoluteTime(c.headers);
  assert.ok(c.signal instanceof AbortSignal);
  const body = JSON.parse(c.body);
  assert.deepEqual(body, {
    msg_id: MSG.msg_id,
    chat_jid: MSG.chat_jid,
    sender: MSG.sender,
    ts: MSG.ts,
    text: MSG.text,
    edited: false,
  });
  assert.ok(!("media_ref" in body) && !("reply_to_msg_id" in body) && !("extra_internal" in body));
});

test("core_client_implements_port_against_mock: optional fields sent when present, base URL slash", async () => {
  const clock = fakeClock(10);
  const { transport, calls } = mockTransport(clock, [ACCEPTED(false)]);
  const client = createCoreClient({ config: { baseUrl: `${BASE}/`, token: TOKEN }, clock, transport });
  const msg = deepFreeze({
    msg_id: "m2",
    chat_jid: "c",
    sender: "s",
    ts: "2026-11-28T10:00:01Z",
    media_ref: "media/abc",
    reply_to_msg_id: "m1",
    edited: true,
  });
  await run(clock, client.inbound(msg, 10, 0));
  assert.equal(calls[0].url, `${BASE}/v1/wa/inbound`);
  assert.deepEqual(JSON.parse(calls[0].body), {
    msg_id: "m2",
    chat_jid: "c",
    sender: "s",
    ts: "2026-11-28T10:00:01Z",
    media_ref: "media/abc",
    reply_to_msg_id: "m1",
    edited: true,
  });
  assert.equal(calls[0].headers["X-Elapsed-Ms"], "0");
  assert.equal(calls[0].headers["X-Budget-Ms"], "0");
});

test("core_client_implements_port_against_mock: X-Elapsed-Ms is now - t0, floored at 0", async () => {
  const { clock, calls, client } = setup([
    problem(503, "HELD", 3006),
    problem(503, "HELD", 3006),
    problem(503, "HELD", 3006),
    ACCEPTED(false),
  ]);
  const t0 = clock.now() - 700;
  await run(clock, client.deliver(MSG, t0, 57_850));
  const elapsed = calls.map((c) => Number(c.headers["X-Elapsed-Ms"]));
  assert.deepEqual(
    elapsed,
    calls.map((c) => c.start - t0),
  );
  for (let i = 1; i < elapsed.length; i++) assert.ok(elapsed[i] > elapsed[i - 1]);
  for (const c of calls) {
    assert.equal(c.headers["X-Budget-Ms"], "57850");
    assertNoAbsoluteTime(c.headers);
  }

  const later = setup([ACCEPTED(false)]);
  await run(later.clock, later.client.inbound(MSG, later.clock.now() + 99, 1));
  assert.equal(later.calls[0].headers["X-Elapsed-Ms"], "0");
});

test("core_client_implements_port_against_mock: 202 accepted and 200 replay", async () => {
  const stored = { reply: "Booked 100 g", trade_id: "T-1", nested: { ok: true } };
  const a = setup([ACCEPTED(true)]);
  assert.deepEqual(await run(a.clock, a.client.inbound(MSG, a.clock.now(), 1)), {
    ok: true,
    ack: { kind: "accepted", eyes: true },
  });

  const r = setup([
    { status: 200, headers: { "idempotent-replay": "true" }, body: JSON.stringify(stored) },
  ]);
  const states = [];
  const outcome = await run(r.clock, r.client.deliver(MSG, r.clock.now(), 1, (s) => states.push(s)));
  assert.deepEqual(outcome, { kind: "delivered", ack: { kind: "replay", body: stored } });
  assert.deepEqual(states, []);
  assert.equal(r.calls.length, 1);
});

test("core_client_implements_port_against_mock: try aborted via AbortSignal at exactly 5000 ms", async () => {
  for (const step of ["hang", "never"]) {
    const { clock, calls, client } = setup([step]);
    const start = clock.now();
    const result = await run(clock, client.inbound(MSG, start, 1));
    assert.equal(calls.length, 1);
    assert.equal(calls[0].signal.aborted, true);
    assert.equal(calls[0].abortedAt - start, 5000, `${step}: aborted at ${calls[0].abortedAt - start}`);
    assert.equal(clock.now() - start, 5000);
    assert.equal(result.ok, false);
    assert.equal(result.error.kind, "timeout");
    assert.equal(result.error.retryable, true);
  }
});

test("core_client_implements_port_against_mock: backoff 1,2,4,8,16 s then capped at 30 s", async () => {
  const { clock, calls, client } = setup([problem(503, "HELD", 3006)]);
  await run(clock, client.deliver(MSG, clock.now(), 1));
  const w = waits(calls);
  assert.deepEqual(w.slice(0, 7), [1000, 2000, 4000, 8000, 16000, 30000, 30000]);
  for (const x of w.slice(5)) assert.equal(x, 30000);
  // A finished try leaves no pending 5 s timer behind.
  assert.equal(clock.timers.length, 0);
});

test("core_client_implements_port_against_mock: retry_after_ms honoured and clamped, step advances", async () => {
  const a = setup([
    problem(503, "BUSY", 3004, { retry_after_ms: 2500 }),
    problem(503, "QUORUM_LOST", 3001, { retry_after_ms: 90000 }),
    ACCEPTED(false),
  ]);
  await run(a.clock, a.client.deliver(MSG, a.clock.now(), 1));
  assert.deepEqual(waits(a.calls), [2500, 30000]);

  const b = setup([
    problem(503, "BUSY", 3004, { retry_after_ms: 100 }),
    problem(503, "HELD", 3006),
    problem(503, "BUSY", 3004, { retry_after_ms: 0 }),
    ACCEPTED(false),
  ]);
  await run(b.clock, b.client.deliver(MSG, b.clock.now(), 1));
  assert.deepEqual(waits(b.calls), [100, 2000, 0]);
});

test("core_client_implements_port_against_mock: 503 with unknown or missing code is retryable", async () => {
  const { clock, calls, client } = setup([
    { status: 503, headers: {}, body: "<html>bad gateway</html>" },
    problem(503, "SOMETHING_NEW", 3999),
    ACCEPTED(false),
  ]);
  const states = [];
  const outcome = await run(clock, client.deliver(MSG, clock.now(), 1, (s) => states.push(s)));
  assert.equal(outcome.kind, "delivered");
  assert.equal(calls.length, 3);
  assert.deepEqual(states, ["HELD", "HELD"]);
});

test("core_client_implements_port_against_mock: deliver keeps no state across calls", async () => {
  const clock = fakeClock(0);
  const script = [problem(503, "HELD", 3006), ACCEPTED(false)];
  const { transport, calls } = mockTransport(clock, (_, i) => script[i % 2]);
  const client = createCoreClient({ config: { baseUrl: BASE, token: TOKEN }, clock, transport });
  await run(clock, client.deliver(MSG, clock.now(), 1));
  await run(clock, client.deliver(MSG, clock.now(), 1));
  assert.equal(calls.length, 4);
  assert.deepEqual(waits(calls.slice(0, 2)), [1000]);
  assert.deepEqual(waits(calls.slice(2, 4)), [1000]);
});

// --- core_client_errors_typed_zero_writes ----------------------------------

const NON_RETRYABLE = [
  ["401", problem(401, "UNAUTHORIZED", 1005), { kind: "unauthorized", status: 401, code: "UNAUTHORIZED" }],
  [
    "422",
    problem(422, "VALIDATION", 1001, { fields: [{ path: "/msg_id", rule: "minLength" }] }),
    { kind: "validation", status: 422, code: "VALIDATION" },
  ],
  ["500", problem(500, "INTERNAL", 9000), { kind: "internal", status: 500, code: "INTERNAL" }],
  ["418", { status: 418, headers: {}, body: "teapot" }, { kind: "unexpected_response", status: 418 }],
  ["202 bad JSON", { status: 202, headers: {}, body: "{not json" }, { kind: "unexpected_response", status: 202 }],
  ["202 wrong shape", { status: 202, headers: {}, body: '{"state":"IN_PROGRESS"}' }, { kind: "unexpected_response", status: 202 }],
  ["200 bad JSON", { status: 200, headers: {}, body: "" }, { kind: "unexpected_response", status: 200 }],
];

for (const [name, response, expected] of NON_RETRYABLE) {
  test(`core_client_errors_typed_zero_writes: ${name} is a typed error, one call, no retry`, async () => {
    const snapshot = structuredClone(MSG);
    const { clock, calls, client } = setup([response, ACCEPTED(false)]);
    const states = [];
    const outcome = await run(clock, client.deliver(MSG, clock.now(), 1, (s) => states.push(s)));

    assert.equal(calls.length, 1);
    assert.deepEqual(states, []);
    assert.equal(outcome.kind, "failed");
    assert.equal(outcome.error.retryable, false);
    for (const [k, v] of Object.entries(expected)) assert.equal(outcome.error[k], v, k);
    if (expected.code) {
      assert.equal(outcome.error.code_num, JSON.parse(response.body).code_num);
      assert.equal(outcome.error.trace_id, "trace-abc");
    }
    if (name === "422") assert.deepEqual(outcome.error.fields, [{ path: "/msg_id", rule: "minLength" }]);
    assert.deepEqual(MSG, snapshot);
    assertNoToken(outcome);
    assertNoToken(outcome.error);

    const single = setup([response]);
    const result = await run(single.clock, single.client.inbound(MSG, single.clock.now(), 1));
    assert.equal(result.ok, false);
    assert.equal(result.error.kind, expected.kind);
    assertNoToken(result);
  });
}

test("core_client_errors_typed_zero_writes: transport reject or sync throw is a typed network error", async () => {
  const snapshot = structuredClone(MSG);
  const r = setup(["reject"]);
  const result = await run(r.clock, r.client.inbound(MSG, r.clock.now(), 1));
  assert.equal(r.calls.length, 1);
  assert.equal(result.ok, false);
  assert.equal(result.error.kind, "network");
  assert.equal(result.error.retryable, true);
  assertNoToken(result);

  const clock = fakeClock(0);
  const throwing = () => {
    throw new Error(`boom ${TOKEN} ${MSG.text}`);
  };
  const client = createCoreClient({ config: { baseUrl: BASE, token: TOKEN }, clock, transport: throwing });
  const thrown = await run(clock, client.inbound(MSG, 0, 1));
  assert.equal(thrown.ok, false);
  assert.equal(thrown.error.kind, "network");
  assertNoToken(thrown);
  assert.ok(!JSON.stringify(thrown).includes(MSG.text), "message text leaked into error");

  const failed = await run(clock, client.deliver(MSG, clock.now(), 1));
  assert.equal(failed.kind, "failed");
  assert.equal(failed.error.kind, "retry_exhausted");
  assertNoToken(failed);
  assert.deepEqual(MSG, snapshot);
});

test("core_client_errors_typed_zero_writes: a throwing onState does not make deliver reject", async () => {
  const { clock, client } = setup([problem(503, "HELD", 3006), ACCEPTED(false)]);
  const outcome = await run(
    clock,
    client.deliver(MSG, clock.now(), 1, () => {
      throw new Error("caller bug");
    }),
  );
  assert.equal(outcome.kind, "delivered");
});

test("core_client_errors_typed_zero_writes: src/core_client imports no write-capable module", () => {
  const dir = fileURLToPath(new URL("../../src/core_client/", import.meta.url));
  const files = [];
  const walk = (d) => {
    for (const name of readdirSync(d)) {
      const p = join(d, name);
      if (statSync(p).isDirectory()) walk(p);
      else files.push(p);
    }
  };
  walk(dir);
  assert.ok(files.length > 0);
  const banned =
    /from\s+['"](node:)?(fs|fs\/promises|child_process|net|http|https|http2|dgram|cluster|worker_threads)['"]|require\(|import\(/;
  for (const f of files) {
    assert.ok(!banned.test(readFileSync(f, "utf8")), `${f} imports a write-capable module`);
  }
});
