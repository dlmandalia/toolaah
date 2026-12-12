// CR-123 tests: real HTTP on 127.0.0.1 with port 0. All time comes from FakeClock.
import assert from 'node:assert/strict';
import * as fsp from 'node:fs/promises';
import { createServer, request } from 'node:http';
import { connect, type AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';

import { FakeClock } from '../../src/clock.ts';
import {
  HEALTH_PATH,
  TEST_CLOCK_PATH,
  TestListenerRoleError,
  startTestListener,
  type TestListener,
} from '../../src/fake/test_listener.ts';
import { openSendLog } from '../../src/send_log/index.ts';
import { TimerClock, type HoldingDue, type HoldingStore } from '../../src/timer_clock/index.ts';

const START_MS = Date.UTC(2026, 0, 1, 0, 0, 0);
const SET = '2026-11-27T04:30:00Z';

type Ctx = { after(fn: () => Promise<void> | void): void };

async function listen(
  t: Ctx,
  clock: FakeClock,
  queueWritable: () => boolean | Promise<boolean> = () => true,
): Promise<TestListener> {
  const l = await startTestListener({ role: 'test', clock, queueWritable, host: '127.0.0.1', port: 0 });
  t.after(() => l.close());
  return l;
}

const url = (l: TestListener, path: string): string => `http://127.0.0.1:${l.address.port}${path}`;

function postClock(l: TestListener, body: string | Uint8Array): Promise<Response> {
  return fetch(url(l, TEST_CLOCK_PATH), { method: 'POST', headers: { 'content-type': 'application/json' }, body });
}

function snapshot(clock: FakeClock): { wall: number; mono: number } {
  return { wall: clock.nowUtcMs(), mono: clock.monotonicMs() };
}

test('set then advance 45000 ms is seen by send_log at and the TimerClock holding timer', async (t) => {
  const clock = new FakeClock(START_MS);
  const l = await listen(t, clock);
  const dir = await fsp.mkdtemp(join(tmpdir(), 'test_listener-'));
  t.after(() => fsp.rm(dir, { recursive: true, force: true }));

  const set = await postClock(l, JSON.stringify({ set: SET }));
  assert.equal(set.status, 204);
  assert.equal(await set.text(), '');
  assert.equal(clock.nowUtcMs(), Date.parse(SET));

  const due: HoldingDue[] = [];
  const store: HoldingStore = { listPending: async () => [], markHoldingDue: async () => undefined };
  const timer = new TimerClock({ clock, store, onHoldingDue: (d) => due.push(d), onError: () => undefined });
  t.after(() => timer.stop());
  assert.deepEqual(timer.arm({ msgId: 'm1', chatJid: 'c1', t1Ms: clock.nowUtcMs(), holdingMarked: false }), { ok: true });

  const almost = await postClock(l, JSON.stringify({ advance_ms: 44_999 }));
  assert.equal(almost.status, 204);
  assert.deepEqual(due, [], 'holding is not due before 45 000 ms');

  const rest = await postClock(l, JSON.stringify({ advance_ms: 1 }));
  assert.equal(rest.status, 204);
  assert.deepEqual(due, [{ msgId: 'm1', chatJid: 'c1' }]);

  const opened = await openSendLog({ data_dir: dir, clock });
  assert.ok(opened.ok);
  assert.deepEqual(await opened.value.attempting({ idem_key: 'k1', att: 1 }), { ok: true, value: undefined });
  const line = (await fsp.readFile(join(dir, 'send_log', 'booking.jsonl'), 'utf8')).trim();
  assert.equal(JSON.parse(line).at, '2026-11-27T04:30:45.000Z');
});

test('one advance_ms 45000 after set makes the armed holding timer due, and the send_log at moves with it', async (t) => {
  const clock = new FakeClock(START_MS);
  const l = await listen(t, clock);
  const dir = await fsp.mkdtemp(join(tmpdir(), 'test_listener-'));
  t.after(() => fsp.rm(dir, { recursive: true, force: true }));

  assert.equal((await postClock(l, JSON.stringify({ set: SET }))).status, 204);
  const due: HoldingDue[] = [];
  const store: HoldingStore = { listPending: async () => [], markHoldingDue: async () => undefined };
  const timer = new TimerClock({ clock, store, onHoldingDue: (d) => due.push(d), onError: () => undefined });
  t.after(() => timer.stop());
  timer.arm({ msgId: 'm1', chatJid: 'c1', t1Ms: clock.nowUtcMs(), holdingMarked: false });
  assert.deepEqual(due, []);

  assert.equal((await postClock(l, JSON.stringify({ advance_ms: 45_000 }))).status, 204);
  assert.deepEqual(due, [{ msgId: 'm1', chatJid: 'c1' }]);
  assert.equal(clock.monotonicMs(), 45_000);

  const opened = await openSendLog({ data_dir: dir, clock });
  assert.ok(opened.ok);
  await opened.value.attempting({ idem_key: 'k1', att: 1 });
  const line = (await fsp.readFile(join(dir, 'send_log', 'booking.jsonl'), 'utf8')).trim();
  assert.equal(JSON.parse(line).at, '2026-11-27T04:30:45.000Z');
});

test('set accepts fractional seconds and may move wall time backwards; advance_ms 0 is a no-op', async (t) => {
  const clock = new FakeClock(Date.UTC(2027, 0, 1));
  const l = await listen(t, clock);
  assert.equal((await postClock(l, '{"set":"2026-02-28T23:59:59.123456789Z"}')).status, 204);
  assert.equal(clock.nowUtcMs(), Date.UTC(2026, 1, 28, 23, 59, 59, 123));
  assert.equal(clock.monotonicMs(), 0);
  assert.equal((await postClock(l, '{"advance_ms":0}')).status, 204);
  assert.deepEqual(snapshot(clock), { wall: Date.UTC(2026, 1, 28, 23, 59, 59, 123), mono: 0 });
});

const BAD_BODIES: Array<[string, string | Uint8Array]> = [
  ['no key {}', '{}'],
  ['both keys', JSON.stringify({ set: SET, advance_ms: 5 })],
  ['an extra key', JSON.stringify({ advance_ms: 5, extra: 1 })],
  ['an unknown key', JSON.stringify({ advance: 5 })],
  ['an array', JSON.stringify([{ advance_ms: 5 }])],
  ['a string', JSON.stringify('advance_ms')],
  ['null', 'null'],
  ['a number', '5'],
  ['advance_ms as a string', JSON.stringify({ advance_ms: '5' })],
  ['advance_ms null', JSON.stringify({ advance_ms: null })],
  ['a negative advance_ms', JSON.stringify({ advance_ms: -1 })],
  ['a fractional advance_ms', JSON.stringify({ advance_ms: 1.5 })],
  ['an unsafe-integer advance_ms', '{"advance_ms":9007199254740992}'],
  ['an exponent past MAX_SAFE_INTEGER', '{"advance_ms":1e300}'],
  ['set as a number', JSON.stringify({ set: Date.parse(SET) })],
  ['set with +05:30', JSON.stringify({ set: '2026-11-27T10:00:00+05:30' })],
  ['set with +00:00', JSON.stringify({ set: '2026-11-27T04:30:00+00:00' })],
  ['set with no offset', JSON.stringify({ set: '2026-11-27T04:30:00' })],
  ['set as a date only', JSON.stringify({ set: '2026-11-27' })],
  ['set with a lowercase z', JSON.stringify({ set: '2026-11-27T04:30:00z' })],
  ['set with a space separator', JSON.stringify({ set: '2026-11-27 04:30:00Z' })],
  ['set with 10 fraction digits', JSON.stringify({ set: '2026-11-27T04:30:00.1234567890Z' })],
  ['set with an impossible date 02-30', JSON.stringify({ set: '2026-02-30T00:00:00Z' })],
  ['set with an impossible hour 24', JSON.stringify({ set: '2026-11-27T24:00:00Z' })],
  ['set with a leap second', JSON.stringify({ set: '2026-12-31T23:59:60Z' })],
  ['set as free text', JSON.stringify({ set: 'tomorrow' })],
  ['invalid JSON', '{"advance_ms":'],
  ['an empty body', ''],
  ['invalid UTF-8', new Uint8Array([0x7b, 0x22, 0x73, 0x65, 0x74, 0x22, 0x3a, 0x22, 0xff, 0x22, 0x7d])],
  ['a body over the 4096-byte cap', '{"advance_ms":5}' + ' '.repeat(5000)],
];

for (const [name, body] of BAD_BODIES) {
  test(`POST /v1/test/clock with ${name} is 400 and leaves the clock unchanged`, async (t) => {
    const clock = new FakeClock(START_MS);
    const l = await listen(t, clock);
    const before = snapshot(clock);
    const res = await postClock(l, body);
    assert.equal(res.status, 400);
    assert.match(res.headers.get('content-type') ?? '', /application\/json/);
    const text = await res.text();
    const parsed = JSON.parse(text) as Record<string, unknown>;
    assert.deepEqual(Object.keys(parsed), ['error']);
    assert.equal(typeof parsed.error, 'string');
    if (typeof body === 'string' && body.length > 2) assert.ok(!text.includes(body), 'the request body is not echoed');
    assert.deepEqual(snapshot(clock), before);
  });
}

test('a body just under the cap is accepted, so the cap is what rejects the oversized one', async (t) => {
  const clock = new FakeClock(START_MS);
  const l = await listen(t, clock);
  const body = '{"advance_ms":5}' + ' '.repeat(4096 - 16);
  assert.equal(new TextEncoder().encode(body).length, 4096);
  assert.equal((await postClock(l, body)).status, 204);
  assert.equal(clock.monotonicMs(), 5);
});

test('concurrent advances run one at a time and both land', async (t) => {
  const clock = new FakeClock(START_MS);
  const l = await listen(t, clock);
  const [a, b] = await Promise.all([postClock(l, '{"advance_ms":10}'), postClock(l, '{"advance_ms":10}')]);
  assert.deepEqual([a.status, b.status], [204, 204]);
  assert.deepEqual(snapshot(clock), { wall: START_MS + 20, mono: 20 });
});

test('GET /healthz is 200 when the queue probe is true, sync or async', async (t) => {
  const clock = new FakeClock(START_MS);
  for (const probe of [() => true, async () => true]) {
    const l = await listen(t, clock, probe);
    const res = await fetch(url(l, HEALTH_PATH));
    assert.equal(res.status, 200);
    await res.arrayBuffer();
  }
});

test('GET /healthz is 503 when the queue probe is false, throws or rejects', async (t) => {
  const clock = new FakeClock(START_MS);
  const probes: Array<() => boolean | Promise<boolean>> = [
    () => false,
    async () => false,
    () => {
      throw new Error('disk gone');
    },
    async () => {
      throw new Error('disk gone');
    },
  ];
  for (const probe of probes) {
    const l = await listen(t, clock, probe);
    const res = await fetch(url(l, HEALTH_PATH));
    assert.equal(res.status, 503);
    assert.deepEqual(await res.json(), { error: 'queue_not_writable' });
  }
  assert.deepEqual(snapshot(clock), { wall: START_MS, mono: 0 });
});

test('an unknown path is 404 and leaves the clock unchanged', async (t) => {
  const clock = new FakeClock(START_MS);
  const l = await listen(t, clock);
  for (const [method, path] of [
    ['POST', '/v1/test/clock/'],
    ['POST', '/v1/test/clocks'],
    ['GET', '/'],
    ['POST', '/v1/test/time'],
  ]) {
    const res = await fetch(url(l, path), method === 'POST' ? { method, body: '{"advance_ms":5}' } : { method });
    assert.equal(res.status, 404, `${method} ${path}`);
    assert.deepEqual(await res.json(), { error: 'not_found' });
  }
  assert.deepEqual(snapshot(clock), { wall: START_MS, mono: 0 });
});

test('a wrong method on a known path is 405 and leaves the clock unchanged', async (t) => {
  const clock = new FakeClock(START_MS);
  const l = await listen(t, clock);
  const cases: Array<[string, string, string]> = [
    ['GET', TEST_CLOCK_PATH, 'POST'],
    ['PUT', TEST_CLOCK_PATH, 'POST'],
    ['POST', HEALTH_PATH, 'GET'],
    ['DELETE', HEALTH_PATH, 'GET'],
  ];
  for (const [method, path, allow] of cases) {
    const init = method === 'GET' || method === 'DELETE' ? { method } : { method, body: '{"advance_ms":5}' };
    const res = await fetch(url(l, path), init);
    assert.equal(res.status, 405, `${method} ${path}`);
    assert.equal(res.headers.get('allow'), allow);
    assert.deepEqual(await res.json(), { error: 'method_not_allowed' });
  }
  assert.deepEqual(snapshot(clock), { wall: START_MS, mono: 0 });
});

test('a client that aborts mid-body does not crash the listener', async (t) => {
  const clock = new FakeClock(START_MS);
  const l = await listen(t, clock);
  await new Promise<void>((resolve) => {
    const req = request({ host: '127.0.0.1', port: l.address.port, method: 'POST', path: TEST_CLOCK_PATH, headers: { 'content-length': '100' } });
    req.on('error', () => resolve());
    req.write('{"advance_ms":', () => {
      req.destroy();
      resolve();
    });
  });
  const res = await postClock(l, '{"advance_ms":5}');
  assert.equal(res.status, 204);
  assert.equal(clock.monotonicMs(), 5);
});

/** A port that was free a moment ago. */
async function freePort(): Promise<number> {
  const s = createServer();
  await new Promise<void>((resolve) => s.listen(0, '127.0.0.1', resolve));
  const { port } = s.address() as AddressInfo;
  await new Promise<void>((resolve) => s.close(() => resolve()));
  return port;
}

/** True when something accepts a TCP connection on the port. */
function listening(port: number): Promise<boolean> {
  return new Promise((resolve) => {
    const sock = connect(port, '127.0.0.1');
    sock.once('connect', () => {
      sock.destroy();
      resolve(true);
    });
    sock.once('error', () => resolve(false));
  });
}

for (const role of ['primary', '', 'Test', 'standby', 'wa']) {
  test(`role ${JSON.stringify(role)} rejects with TestListenerRoleError, opens no socket and never touches the clock`, async () => {
    const touched: PropertyKey[] = [];
    const clock = new Proxy(new FakeClock(START_MS), {
      get(target, key) {
        touched.push(key);
        return Reflect.get(target, key);
      },
    });
    const port = await freePort();
    await assert.rejects(
      startTestListener({ role, clock, queueWritable: () => true, host: '127.0.0.1', port }),
      (e: unknown) => e instanceof TestListenerRoleError && e.code === 'ROLE_NOT_TEST',
    );
    assert.deepEqual(touched, []);
    assert.equal(await listening(port), false);
    // The fixed port is still free: the refused call never bound it.
    const s = createServer();
    await new Promise<void>((resolve, reject) => {
      s.once('error', reject);
      s.listen(port, '127.0.0.1', resolve);
    });
    await new Promise<void>((resolve) => s.close(() => resolve()));
  });
}

test('role test binds the asked host and reports the real port', async (t) => {
  const clock = new FakeClock(START_MS);
  const l = await listen(t, clock);
  assert.equal(l.address.host, '127.0.0.1');
  assert.ok(l.address.port > 0);
  assert.equal(await listening(l.address.port), true);
});
