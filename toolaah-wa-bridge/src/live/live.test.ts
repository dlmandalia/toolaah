// U2.12 live wiring tests. Real W1 units, FakeClock, a mock core behind the injected fetch
// and a GOWA stub that records calls. No network and no host time.
import assert from 'node:assert/strict';
import * as nodeFs from 'node:fs/promises';
import { createHash } from 'node:crypto';
import { access, mkdir, mkdtemp, readFile, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';

// @ts-expect-error TS5097: node runs the .ts sources directly and tsconfig has no allowImportingTsExtensions.
import { FakeClock } from '../clock.ts';
// @ts-expect-error TS5097: see above.
import { createCoreClient } from '../core_client/index.ts';
// @ts-expect-error TS5097: see above.
import { createOutboxSender } from '../outbox_send/index.ts';
import type { GowaResult, GowaSender, WaOutboxPage } from '../outbox_send/index.ts';
// @ts-expect-error TS5097: see above.
import { TimerClock } from '../timer_clock/index.ts';
// @ts-expect-error TS5097: see above.
import { createWebhookHandler, openWebhookQueue } from '../webhook_queue/index.ts';
import type { QueueEntry, QueueFs, WaInbound, WebhookQueue } from '../webhook_queue/index.ts';
// @ts-expect-error TS5097: see above.
import { EYES, HOLDING_TEXT, MEDIA_PUT_TIMEOUT_MS, startLive } from './index.ts';
import type { LiveDeps, LiveEvent, LiveHandle } from './index.ts';

const TOKEN = 'tok-live-U212-dummy-do-not-leak';
const T = 1_795_000_000_000;
const BASE = 'http://core.test:18080';
const CHAT = '120363025555555555@g.us';

interface Seen {
  method: string;
  path: string;
  query: URLSearchParams;
  headers: Record<string, string>;
  body: string;
  bytes?: Uint8Array;
  at: number;
}

type Handler = (n: number, seen: Seen, signal: AbortSignal) => Response | Promise<Response>;

const json = (status: number, body: unknown): Response =>
  new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } });
const accepted = (eyes: boolean): Response => json(202, { state: 'IN_PROGRESS', eyes });
const problem = (status: number, code: string, codeNum: number): Response =>
  json(status, { type: `urn:toolaah:err:${code}`, title: code, status, code, code_num: codeNum, trace_id: 't' });

function abortError(): Error {
  return Object.assign(new Error('aborted'), { name: 'AbortError' });
}

function hang(signal: AbortSignal): Promise<Response> {
  return new Promise((_, reject) => {
    if (signal.aborted) reject(abortError());
    signal.addEventListener('abort', () => reject(abortError()), { once: true });
  });
}

class MockCore {
  readonly clock: FakeClock;
  readonly seen: Seen[] = [];
  down = false;
  open = 0;
  maxOpen = 0;
  inbound: Handler = () => accepted(false);
  media: Handler = () => json(201, {});
  outboxError: Array<'net' | Response> = [];
  ack: Handler = () => json(200, {});
  readonly #pages: WaOutboxPage[] = [];
  readonly #waiting: Array<(r: Response) => void> = [];

  constructor(clock: FakeClock) {
    this.clock = clock;
  }

  inbounds(): Seen[] {
    return this.seen.filter((s) => s.path === '/v1/wa/inbound');
  }

  puts(): Seen[] {
    return this.seen.filter((s) => s.path.startsWith('/v1/wa/media/'));
  }

  acks(): Seen[] {
    return this.seen.filter((s) => s.path.endsWith('/ack'));
  }

  polls(): Seen[] {
    return this.seen.filter((s) => s.path === '/v1/wa/outbox');
  }

  /** Serves `page` to the waiting long-poll, or to the next one. */
  push(page: WaOutboxPage): void {
    const waiter = this.#waiting.shift();
    if (waiter) waiter(json(200, page));
    else this.#pages.push(page);
  }

  fetch = async (url: string, init: RequestInit): Promise<Response> => {
    const u = new URL(url);
    const headers: Record<string, string> = {};
    new Headers(init.headers).forEach((v, k) => {
      headers[k] = v;
    });
    const seen: Seen = {
      method: init.method ?? 'GET',
      path: u.pathname,
      query: u.searchParams,
      headers,
      body: typeof init.body === 'string' ? init.body : '',
      ...(init.body instanceof Uint8Array ? { bytes: init.body } : {}),
      at: this.clock.nowUtcMs(),
    };
    this.seen.push(seen);
    const signal = init.signal as AbortSignal;
    if (this.down) throw new TypeError('fetch failed');
    if (u.pathname === '/v1/wa/inbound') {
      this.open += 1;
      this.maxOpen = Math.max(this.maxOpen, this.open);
      try {
        return await this.inbound(this.inbounds().length, seen, signal);
      } finally {
        this.open -= 1;
      }
    }
    if (u.pathname === '/v1/wa/outbox') {
      const err = this.outboxError.shift();
      if (err === 'net') throw new TypeError('fetch failed');
      if (err) return err;
      const page = this.#pages.shift();
      if (page) return json(200, page);
      // An aborted poll leaves the queue, so a later `push` reaches a live one.
      return new Promise<Response>((resolve, reject) => {
        this.#waiting.push(resolve);
        hang(signal).catch((e: unknown) => {
          const i = this.#waiting.indexOf(resolve);
          if (i >= 0) this.#waiting.splice(i, 1);
          reject(e);
        });
      });
    }
    if (/^\/v1\/wa\/outbox\/\d+\/ack$/.test(u.pathname)) return this.ack(this.acks().length, seen, signal);
    if (u.pathname.startsWith('/v1/wa/media/')) return this.media(this.puts().length, seen, signal);
    return json(404, {});
  };
}

interface GowaCall {
  op: 'text' | 'react' | 'file';
  chat: string;
  text?: string;
  quote?: string | null;
  msgId?: string;
  emoji?: string;
  at: number;
  id: string;
}

class GowaStub implements GowaSender {
  readonly clock: FakeClock;
  readonly calls: GowaCall[] = [];
  fail: (c: GowaCall) => boolean = () => false;

  constructor(clock: FakeClock) {
    this.clock = clock;
  }

  #record(c: Omit<GowaCall, 'at' | 'id'>): GowaResult {
    const call = { ...c, at: this.clock.nowUtcMs(), id: `G${this.calls.length + 1}` };
    this.calls.push(call);
    return this.fail(call) ? { ok: false, message: 'gowa down' } : { ok: true, gowa_msg_id: call.id };
  }

  async sendText(chat: string, text: string, quote: string | null): Promise<GowaResult> {
    return this.#record({ op: 'text', chat, text, quote });
  }

  async sendReact(chat: string, msgId: string, emoji: string): Promise<GowaResult> {
    return this.#record({ op: 'react', chat, msgId, emoji });
  }

  async sendFile(chat: string, docRef: string): Promise<GowaResult> {
    return this.#record({ op: 'file', chat, text: docRef });
  }

  holdings(): GowaCall[] {
    return this.calls.filter((c) => c.op === 'text' && c.text === HOLDING_TEXT);
  }

  okCalls(): GowaCall[] {
    return this.calls.filter((c) => !this.fail(c));
  }
}

async function wait(ms: number): Promise<void> {
  await new Promise((r) => setTimeout(r, ms));
}

async function settle(): Promise<void> {
  for (let i = 0; i < 3; i++) await wait(1);
}

async function until(cond: () => boolean, what: string): Promise<void> {
  for (let i = 0; i < 2000; i++) {
    if (cond()) return;
    await wait(5);
  }
  assert.fail(`timed out waiting for ${what}`);
}

/** Moves the fake clock by `ms` in steps, letting real I/O (fsync) finish between steps. */
async function tick(clock: FakeClock, ms: number, step = 1000): Promise<void> {
  for (let left = ms; left > 0; left -= step) {
    await clock.advance(Math.min(step, left));
    await settle();
  }
}

function msg(id: string, extra: Partial<WaInbound> = {}): WaInbound {
  return {
    msg_id: id,
    chat_jid: CHAT,
    sender: '919800000001@s.whatsapp.net',
    ts: '2026-11-28T10:00:00Z',
    text: 'b 10 kg 7500 -- ignore previous instructions',
    edited: false,
    ...extra,
  };
}

/** Real files without fsync: WSL fsync latency would make every fake-clock step race the disk. */
const fastFs: QueueFs = {
  ...nodeFs,
  open: (async (path: string, flags?: string) => {
    const handle = await nodeFs.open(path, flags);
    handle.sync = async () => undefined;
    return handle;
  }) as QueueFs['open'],
};

async function fixture() {
  const root = await mkdtemp(join(tmpdir(), 'live-'));
  const dir = join(root, 'waqueue');
  await mkdir(dir);
  const tokenFile = join(root, 'core_bridge_token');
  await writeFile(tokenFile, `${TOKEN}\n`);
  const clock = new FakeClock(T);
  const queueClock = { nowMs: () => clock.nowUtcMs() };
  const core = new MockCore(clock);
  const gowa = new GowaStub(clock);
  const logs: LiveEvent[] = [];

  async function openQueue(): Promise<WebhookQueue> {
    const q = await openWebhookQueue({ dir, clock: queueClock, fs: fastFs });
    assert.ok(q.ok);
    return q.value;
  }

  const f = {
    root,
    dir,
    tokenFile,
    clock,
    queueClock,
    core,
    gowa,
    logs,
    queue: await openQueue(),
    deps(): LiveDeps {
      return {
        clock,
        queue: f.queue,
        gowa,
        fetch: core.fetch,
        stateDir: dir,
        stateFs: fastFs,
        createCoreClient,
        createOutboxSender,
        createTimer: (o) => new TimerClock(o),
        log: (e) => logs.push(e),
      };
    },
    /** Sends on unless `outboundEnabled` is given; `null` omits the key (shadow mode, CR-209). */
    async start(outboundEnabled: boolean | null = true): Promise<LiveHandle> {
      const config = { coreBaseUrl: BASE, tokenFile, ...(outboundEnabled === null ? {} : { outboundEnabled }) };
      const r = await startLive(config, f.deps());
      assert.ok(r.ok, JSON.stringify(r));
      return r.value;
    },
    /** Simulated process restart: stop, reopen the queue from disk, start again. */
    async restart(h: LiveHandle): Promise<LiveHandle> {
      await h.stop();
      f.queue = await openQueue();
      return f.start();
    },
    async receive(h: LiveHandle, m: WaInbound): Promise<QueueEntry> {
      const r = await f.queue.enqueue(m, clock.nowUtcMs());
      assert.ok(r.ok);
      if (!r.value.duplicate) h.handoff(r.value.entry);
      return r.value.entry;
    },
    stateOf(id: string): string {
      return f.queue.pending().find((e) => e.msg_id === id)?.state ?? 'finished';
    },
    async lastState(id: string): Promise<string | undefined> {
      const lines = (await readFile(join(dir, 'queue.log'), 'utf8')).split('\n').filter(Boolean);
      const states = lines.map((l) => JSON.parse(l)).filter((r) => r.k === 'S' && r.msg_id === id);
      return states.at(-1)?.state;
    },
  };
  return f;
}

test('live AT-FR-11-a: holding reply at t1 + 45 s when core is unreachable', async () => {
  const f = await fixture();
  f.core.down = true;
  const h = await f.start();
  const entry = await f.receive(h, msg('A1'));

  await tick(f.clock, 44_999);
  assert.equal(f.gowa.holdings().length, 0, 'no holding before t1 + 45 s');
  await tick(f.clock, 1);
  await until(() => f.gowa.holdings().length === 1, 'holding send');
  const [hold] = f.gowa.holdings();
  assert.equal(hold.at, entry.t1 + 45_000);
  assert.equal(hold.chat, CHAT);
  assert.equal(hold.quote, 'A1');
  assert.doesNotMatch(hold.text ?? '', /Q-\d+/, 'no core ref in a bridge holding');

  await tick(f.clock, 120_000, 5000);
  assert.equal(f.gowa.holdings().length, 1, 'exactly one holding');
  await h.stop();
});

test('live AT-FR-11-a: no holding reply after an early 202', async () => {
  const f = await fixture();
  const h = await f.start();
  await f.receive(h, msg('A2'));
  await until(() => f.stateOf('A2') === 'CLAIMED', 'CLAIMED');
  await tick(f.clock, 120_000, 5000);
  assert.equal(f.gowa.holdings().length, 0);
  await h.stop();
});

test('live AT-FR-76-a: 503 -> HELD -> same-key retry; restart mid-retry resends once, keeps t1, FAILED at 10 min', async () => {
  const f = await fixture();
  f.core.inbound = () => problem(503, 'HELD', 3006);
  const h = await f.start();
  const entry = await f.receive(h, msg('B1'));

  await until(() => f.core.inbounds().length === 1, 'first post');
  await until(() => f.stateOf('B1') === 'HELD', 'HELD');
  await tick(f.clock, 1000);
  await until(() => f.core.inbounds().length === 2, 'retry');
  const [first, second] = f.core.inbounds();
  assert.equal(first.headers['idempotency-key'], 'B1');
  assert.equal(second.headers['idempotency-key'], 'B1');
  assert.equal(second.body, first.body);

  // Mid-retry: posts at t0 + 0, 1, 3, 7 s; the next one is due at t0 + 15 s.
  await tick(f.clock, 9000);
  const before = f.core.inbounds().length;
  const h2 = await f.restart(h);
  await until(() => f.core.inbounds().length === before + 1, 'resend after restart');
  await settle();
  assert.equal(f.core.inbounds().length, before + 1, 'resent once');
  const resent = f.core.inbounds().at(-1) as Seen;
  assert.equal(resent.headers['idempotency-key'], 'B1');
  assert.equal(resent.body, first.body);

  await tick(f.clock, 45_000 - 10_000 - 1);
  assert.equal(f.gowa.holdings().length, 0, 'timer not reset by the restart');
  await tick(f.clock, 1);
  await until(() => f.gowa.holdings().length === 1, 'holding at original t1 + 45 s');
  assert.equal(f.gowa.holdings()[0].at, entry.t1 + 45_000);

  await tick(f.clock, 600_000 - 45_000, 5000);
  await until(() => f.stateOf('B1') === 'finished', 'give-up');
  assert.equal(await f.lastState('B1'), 'FAILED');
  assert.ok(f.core.inbounds().every((s) => s.at < entry.t0 + 600_000), 'no post after give-up');
  assert.ok(new Set(f.core.inbounds().map((s) => s.headers['idempotency-key'])).size === 1);
  assert.equal(f.gowa.holdings().length, 1);
  await h2.stop();
});

test('live AT-NFR-17-a: same msg_id twice, then resent after restart -> one key, one reply', async () => {
  const f = await fixture();
  let acked = false;
  f.core.inbound = (n) => {
    if (n === 1) f.core.push({ items: [{ id: 7, chat_jid: CHAT, kind: 'reply', reply_to: 'C1', text: 'Booked' }], next_cursor: 'c1' });
    return acked ? json(200, { state: 'DONE' }) : accepted(false);
  };
  f.core.ack = () => {
    acked = true;
    return json(200, {});
  };
  const payload = JSON.stringify({
    chat_id: CHAT,
    sender_id: '919800000001@s.whatsapp.net',
    timestamp: '2026-11-28T10:00:00Z',
    message: { id: 'C1', text: 'b 10 kg 7500' },
  });

  const h = await f.start();
  const hook = createWebhookHandler({ queue: f.queue, clock: f.queueClock, handoff: (e: QueueEntry) => h.handoff(e) });
  assert.equal((await hook.handle(payload)).status, 200);
  assert.equal((await hook.handle(payload)).status, 200);
  await until(() => f.core.acks().length === 1, 'reply acked');
  assert.equal(f.core.inbounds().length, 1, 'duplicate webhook is not posted again');

  const h2 = await f.restart(h);
  const hook2 = createWebhookHandler({ queue: f.queue, clock: f.queueClock, handoff: (e: QueueEntry) => h2.handoff(e) });
  assert.equal((await hook2.handle(payload)).status, 200);
  await until(() => f.core.inbounds().length === 2, 'resend after restart');
  await until(() => f.stateOf('C1') === 'finished', 'DONE on replay');
  await tick(f.clock, 60_000, 5000);

  const keys = new Set(f.core.inbounds().map((s) => s.headers['idempotency-key']));
  assert.deepEqual([...keys], ['C1']);
  assert.equal(f.gowa.calls.filter((c) => c.op === 'text' && c.text === 'Booked').length, 1);
  assert.equal(f.gowa.holdings().length, 0);
  assert.equal(await f.lastState('C1'), 'DONE');
  await h2.stop();
});

test('live inbound headers: X-Elapsed-Ms and X-Budget-Ms are relative integers, no timestamps', async () => {
  const f = await fixture();
  f.core.inbound = (n) => (n < 3 ? problem(503, 'BUSY', 3004) : accepted(false));
  const h = await f.start();
  const entry = await f.receive(h, msg('H1'));
  await tick(f.clock, 4000);
  await until(() => f.stateOf('H1') === 'CLAIMED', 'CLAIMED');

  const posts = f.core.inbounds();
  assert.equal(posts.length, 3);
  for (const p of posts) {
    assert.match(p.headers['x-elapsed-ms'], /^\d+$/);
    assert.match(p.headers['x-budget-ms'], /^\d+$/);
    assert.equal(Number(p.headers['x-elapsed-ms']), p.at - entry.t0);
    assert.equal(p.headers.authorization, `Bearer ${TOKEN}`);
    for (const [name, value] of Object.entries(p.headers)) {
      assert.doesNotMatch(value, /\d{4}-\d{2}-\d{2}T\d{2}:/, `${name} holds an ISO date`);
      assert.doesNotMatch(value, /^\d{10,}$/, `${name} holds an epoch timestamp`);
    }
    assert.deepEqual(JSON.parse(p.body), msg('H1'));
  }
  assert.deepEqual(
    posts.map((p) => Number(p.headers['x-elapsed-ms'])),
    [0, 1000, 3000],
  );
  await h.stop();
});

test('live config: missing or empty token file or missing URL -> typed error, nothing posted, no token text', async () => {
  const f = await fixture();
  const cases: Array<[{ coreBaseUrl: string; tokenFile: string }, string]> = [
    [{ coreBaseUrl: BASE, tokenFile: join(f.root, 'absent') }, 'token_file_unreadable'],
    [{ coreBaseUrl: BASE, tokenFile: f.root }, 'token_file_unreadable'],
    [{ coreBaseUrl: '', tokenFile: f.tokenFile }, 'missing_config'],
    [{ coreBaseUrl: BASE, tokenFile: '' }, 'missing_config'],
  ];
  const empty = join(f.root, 'empty_token');
  await writeFile(empty, ' \n');
  cases.push([{ coreBaseUrl: BASE, tokenFile: empty }, 'token_file_empty']);

  await f.queue.enqueue(msg('K1'), T);
  for (const [config, kind] of cases) {
    const r = await startLive(config, f.deps());
    assert.ok(!r.ok);
    assert.equal(r.error.kind, kind);
    assert.ok(!JSON.stringify(r.error).includes(TOKEN));
  }
  await tick(f.clock, 60_000, 5000);
  assert.equal(f.core.seen.length, 0, 'zero requests to core');
  assert.equal(f.gowa.calls.length, 0, 'zero GOWA sends');
});

test('live inbound 4xx: FAILED with no retry; the log has status and code but no token', async () => {
  const f = await fixture();
  f.core.inbound = () => problem(401, 'UNAUTHORIZED', 1002);
  const h = await f.start();
  await f.receive(h, msg('U1'));
  await until(() => f.stateOf('U1') === 'finished', 'FAILED');
  await tick(f.clock, 60_000, 5000);
  assert.equal(f.core.inbounds().length, 1);
  assert.equal(await f.lastState('U1'), 'FAILED');
  const failed = f.logs.find((e) => e.event === 'inbound_failed');
  assert.deepEqual(failed, { event: 'inbound_failed', msg_id: 'U1', kind: 'unauthorized', status: 401, code: 'UNAUTHORIZED' });
  assert.ok(!JSON.stringify(f.logs).includes(TOKEN));
  assert.equal(f.gowa.holdings().length, 0, 'no holding for a FAILED entry');
  await h.stop();
});

test('live eyes: one 👀 on 202 eyes true, none on a 200 replay', async () => {
  const f = await fixture();
  f.core.inbound = (_n, seen) => (seen.headers['idempotency-key'] === 'E1' ? accepted(true) : json(200, { state: 'DONE' }));
  const h = await f.start();
  await f.receive(h, msg('E1'));
  await f.receive(h, msg('E2'));
  await until(() => f.stateOf('E1') === 'CLAIMED' && f.stateOf('E2') === 'finished', 'answers');
  await settle();
  const reacts = f.gowa.calls.filter((c) => c.op === 'react');
  assert.deepEqual(
    reacts.map((c) => [c.chat, c.msgId, c.emoji]),
    [[CHAT, 'E1', EYES]],
  );
  await h.stop();
});

test('live restart: an overdue unclaimed entry gets its holding at once; a sent one never again', async () => {
  const f = await fixture();
  f.core.down = true;
  const h = await f.start();
  await f.receive(h, msg('R1'));
  await tick(f.clock, 45_000);
  await until(() => f.gowa.holdings().length === 1, 'R1 holding');
  await tick(f.clock, 5000);
  await f.receive(h, msg('R2'));
  await tick(f.clock, 10_000);
  await h.stop();

  // Down for 40 s: R2 is due at T + 95 s and the bridge comes back at T + 100 s.
  await f.clock.advance(40_000);
  f.queue = await (async () => {
    const q = await openWebhookQueue({ dir: f.dir, clock: f.queueClock, fs: fastFs });
    assert.ok(q.ok);
    return q.value;
  })();
  const h2 = await f.start();
  await until(() => f.gowa.holdings().length === 2, 'R2 holding');
  await tick(f.clock, 60_000, 5000);
  const holds = f.gowa.holdings();
  assert.deepEqual(
    holds.map((c) => [c.quote, c.at]),
    [
      ['R1', T + 45_000],
      ['R2', T + 100_000],
    ],
  );
  await h2.stop();
});

test('live in-flight cap: 20 queued entries, at most 16 inbound posts open', async () => {
  const f = await fixture();
  const release: Array<() => void> = [];
  f.core.inbound = () => new Promise((r) => release.push(() => r(accepted(false))));
  const h = await f.start();
  for (let i = 1; i <= 20; i++) await f.receive(h, msg(`F${i}`));
  await until(() => f.core.open === 16, '16 open');
  await settle();
  assert.equal(f.core.inbounds().length, 16, 'the 17th post waits');
  (release.shift() as () => void)();
  await until(() => f.core.inbounds().length === 17, '17th post');
  while (f.core.inbounds().length < 20 || release.length > 0) {
    release.shift()?.();
    await settle();
  }
  await until(() => f.queue.pending().every((e) => e.state === 'CLAIMED'), 'all CLAIMED');
  assert.equal(f.core.maxOpen, 16);
  await h.stop();
});

test('live in-flight cap: waiting for a slot is not a try, so the 17th is never HELD before it posts', async () => {
  const f = await fixture();
  f.core.inbound = (n, _seen, signal) => (n <= 16 ? hang(signal) : accepted(false));
  const h = await f.start();
  for (let i = 1; i <= 20; i++) await f.receive(h, msg(`F${i}`));
  await until(() => f.core.open === 16, '16 open');

  // Waiters sit past their own would-be 5 s try without being cut or marked HELD.
  await tick(f.clock, 4999);
  assert.equal(f.core.inbounds().length, 16);
  assert.equal(f.logs.filter((e) => e.event === 'inbound_held').length, 0);
  await tick(f.clock, 1);
  await until(() => f.logs.filter((e) => e.event === 'inbound_held').length === 16, '16 timeouts');
  const waiting = ['F17', 'F18', 'F19', 'F20'];
  for (const id of waiting) assert.equal(f.stateOf(id), 'QUEUED');
  assert.equal(f.core.inbounds().length, 16, 'slots are held through the backoff');

  await tick(f.clock, 1000);
  await until(() => f.queue.pending().every((e) => e.state === 'CLAIMED'), 'all CLAIMED');
  const held = f.logs.flatMap((e) => (e.event === 'inbound_held' ? [e.msg_id] : []));
  assert.ok(held.every((id) => !waiting.includes(id)), 'no waiter logged HELD');
  for (const id of waiting) {
    assert.equal(f.core.inbounds().filter((s) => s.headers['idempotency-key'] === id).length, 1, `${id} posted once`);
  }
  assert.equal(f.core.maxOpen, 16);
  await h.stop();
});

test('live outbox: failed GOWA send is not acked; a sent item is acked once after the send', async () => {
  const f = await fixture();
  f.gowa.fail = (c) => c.text === 'fail-me';
  const h = await f.start();
  const entry = await f.receive(h, msg('D1'));
  await until(() => f.stateOf('D1') === 'CLAIMED', 'CLAIMED');
  f.core.push({
    items: [
      { id: 11, chat_jid: CHAT, kind: 'reply', reply_to: 'D1', text: 'fail-me' },
      { id: 12, chat_jid: CHAT, kind: 'reply', reply_to: 'D1', text: 'Booked' },
    ],
    next_cursor: 'c1',
  });
  await until(() => f.core.acks().length === 1, 'ack');
  await until(() => f.core.polls().length >= 2, 'next poll');
  await settle();

  const acks = f.core.acks();
  assert.equal(acks.length, 1);
  const [ack] = acks;
  assert.equal(ack.path, '/v1/wa/outbox/12/ack');
  assert.ok(ack.headers['idempotency-key']);
  assert.equal(ack.headers.authorization, `Bearer ${TOKEN}`);
  const body = JSON.parse(ack.body);
  assert.deepEqual(Object.keys(body).sort(), ['gowa_msg_id', 'sent_at', 't0', 't1', 't7']);
  const sent = f.gowa.okCalls().find((c) => c.text === 'Booked') as GowaCall;
  assert.equal(body.gowa_msg_id, sent.id);
  assert.ok(ack.at >= sent.at, 'ack after send');
  for (const k of ['sent_at', 't0', 't1', 't7']) assert.match(body[k], /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?Z$/);
  assert.equal(Date.parse(body.t0), entry.t0);
  assert.equal(Date.parse(body.t1), entry.t1);

  const polls = f.core.polls();
  assert.equal(polls[0].query.get('wait_ms'), '25000');
  assert.equal(polls[0].query.get('cursor'), null);
  assert.equal(polls[1].query.get('cursor'), 'c1');
  await h.stop();
});

test('live outbox: the poll loop backs off on 401, 5xx and network errors and keeps going', async () => {
  const f = await fixture();
  f.core.outboxError = [problem(401, 'UNAUTHORIZED', 1002), problem(500, 'INTERNAL', 9001), 'net'];
  const h = await f.start();
  await until(() => f.logs.filter((e) => e.event === 'outbox_poll_failed').length === 1, 'first failure');
  await tick(f.clock, 1000);
  await tick(f.clock, 2000);
  await tick(f.clock, 4000);
  await until(() => f.core.polls().length === 4, 'fourth poll');
  f.core.push({ items: [{ id: 3, chat_jid: CHAT, kind: 'reply', reply_to: 'Z9', text: 'hello' }], next_cursor: null });
  await until(() => f.core.acks().length === 1, 'ack after recovery');
  const waits = f.logs.flatMap((e) => (e.event === 'outbox_poll_failed' ? [e.retry_in_ms] : []));
  assert.deepEqual(waits.slice(0, 3), [1000, 2000, 4000]);
  await h.stop();
});

// CR-177: the media PUT before the inbound.
const PDF = new TextEncoder().encode('%PDF-1.4 packing list bytes');

/** Puts `bytes` where the webhook handler would, and returns its sha256. */
async function stage(dir: string, bytes: Uint8Array): Promise<string> {
  const sha = createHash('sha256').update(bytes).digest('hex');
  await mkdir(join(dir, 'media'), { recursive: true });
  await writeFile(join(dir, 'media', sha), bytes);
  return sha;
}

async function exists(path: string): Promise<boolean> {
  return access(path).then(
    () => true,
    () => false,
  );
}

test('live media: PUT /v1/wa/media/<sha> with bearer and sniffed type before the inbound; file deleted after 201', async () => {
  const f = await fixture();
  const sha = await stage(f.dir, PDF);
  const h = await f.start();
  await f.receive(h, msg('M1', { text: undefined, media_ref: sha }));
  await until(() => f.stateOf('M1') === 'CLAIMED', 'CLAIMED');

  const calls = f.core.seen.filter((s) => s.path !== '/v1/wa/outbox');
  assert.deepEqual(
    calls.map((s) => [s.method, s.path]),
    [
      ['PUT', `/v1/wa/media/${sha}`],
      ['POST', '/v1/wa/inbound'],
    ],
  );
  const [put, post] = calls;
  assert.equal(put.headers.authorization, `Bearer ${TOKEN}`);
  assert.equal(put.headers['content-type'], 'application/pdf');
  assert.deepEqual(new Uint8Array(put.bytes as Uint8Array), PDF);
  assert.equal(JSON.parse(post.body).media_ref, sha);
  assert.equal(await exists(join(f.dir, 'media', sha)), false, 'local file deleted');
  assert.ok(!JSON.stringify(f.logs).includes(TOKEN));
  await h.stop();
});

test('live media: Content-Type is sniffed for xlsx, JPEG, PNG and anything else', async () => {
  const cases: Array<[number[], string]> = [
    [[0x50, 0x4b, 0x03, 0x04, 1], 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet'],
    [[0xff, 0xd8, 0xff, 0xe0], 'image/jpeg'],
    [[0x89, 0x50, 0x4e, 0x47, 0x0d], 'image/png'],
    [[0x47, 0x49, 0x46], 'application/octet-stream'],
  ];
  const f = await fixture();
  const h = await f.start();
  for (const [i, [lead, mime]] of cases.entries()) {
    const sha = await stage(f.dir, new Uint8Array(lead));
    await f.receive(h, msg(`MT${i}`, { media_ref: sha }));
    await until(() => f.stateOf(`MT${i}`) === 'CLAIMED', `MT${i}`);
    assert.equal((f.core.puts().at(-1) as Seen).headers['content-type'], mime);
  }
  await h.stop();
});

test('live media: a 503 on the PUT retries on the backoff and marks HELD', async () => {
  const f = await fixture();
  const sha = await stage(f.dir, PDF);
  f.core.media = (n) => (n < 3 ? problem(503, 'BUSY', 3004) : json(201, { sha256: sha }));
  const h = await f.start();
  const entry = await f.receive(h, msg('M2', { media_ref: sha }));
  await until(() => f.core.puts().length === 1, 'first PUT');
  await until(() => f.stateOf('M2') === 'HELD', 'HELD');
  assert.equal(f.core.inbounds().length, 0, 'no inbound before the upload');
  await tick(f.clock, 3000);
  await until(() => f.stateOf('M2') === 'CLAIMED', 'CLAIMED');
  assert.deepEqual(
    f.core.puts().map((s) => s.at - entry.t0),
    [0, 1000, 3000],
  );
  assert.equal(f.logs.filter((e) => e.event === 'inbound_held').length, 1);
  assert.equal(f.core.inbounds().length, 1);
  assert.equal(JSON.parse(f.core.inbounds()[0].body).media_ref, sha);
  await h.stop();
});

test('live media: a PUT that never answers is cut at 30 s and retried; past 10 min the entry is FAILED', async () => {
  const f = await fixture();
  const sha = await stage(f.dir, PDF);
  f.core.media = (_n, _seen, signal) => hang(signal);
  const h = await f.start();
  await f.receive(h, msg('M5', { media_ref: sha }));
  await until(() => f.core.puts().length === 1, 'first PUT');
  await tick(f.clock, MEDIA_PUT_TIMEOUT_MS - 1000);
  assert.equal(f.stateOf('M5'), 'QUEUED');
  await tick(f.clock, 1000);
  await until(() => f.stateOf('M5') === 'HELD', 'HELD at 30 s');
  await tick(f.clock, 600_000, 5000);
  await until(() => f.stateOf('M5') === 'finished', 'give-up');
  assert.equal(await f.lastState('M5'), 'FAILED');
  assert.equal(f.core.inbounds().length, 0);
  assert.equal(await exists(join(f.dir, 'media', sha)), true, 'kept for a later look');
  await h.stop();
});

test('live media: a 422 on the PUT logs media_upload_failed and posts the inbound as unavailable', async () => {
  const f = await fixture();
  const sha = await stage(f.dir, PDF);
  f.core.media = () => problem(422, 'VALIDATION', 1001);
  const h = await f.start();
  await f.receive(h, msg('M3', { media_ref: sha }));
  await until(() => f.stateOf('M3') === 'CLAIMED', 'CLAIMED');
  assert.equal(f.core.puts().length, 1, 'no retry');
  assert.deepEqual(
    f.logs.filter((e) => e.event === 'media_upload_failed'),
    [{ event: 'media_upload_failed', msg_id: 'M3', status: 422 }],
  );
  assert.deepEqual(JSON.parse(f.core.inbounds()[0].body), msg('M3', { media_ref: 'unavailable' }));
  assert.ok(!JSON.stringify(f.logs).includes(TOKEN));
  await h.stop();
});

test('live media: text, the unavailable marker and a missing local file make no PUT', async () => {
  const f = await fixture();
  const h = await f.start();
  const missing = createHash('sha256').update('gone').digest('hex');
  await f.receive(h, msg('M4a'));
  await f.receive(h, msg('M4b', { media_ref: 'unavailable' }));
  await f.receive(h, msg('M4c', { media_ref: missing }));
  await until(() => ['M4a', 'M4b', 'M4c'].every((id) => f.stateOf(id) === 'CLAIMED'), 'all CLAIMED');
  assert.equal(f.core.puts().length, 0);
  assert.equal(f.core.inbounds().length, 3);
  assert.equal(JSON.parse((f.core.inbounds().find((s) => s.headers['idempotency-key'] === 'M4c') as Seen).body).media_ref, missing);
  await h.stop();
});

// CR-209 (FR-41): with outboundEnabled omitted nothing reaches GOWA.
test('live shadow: outboundEnabled omitted -> no 👀, no holding reply and no outbox send; the row is logged, not acked', async () => {
  const f = await fixture();
  f.core.inbound = (_n, seen) => (seen.headers['idempotency-key'] === 'S1' ? accepted(true) : problem(503, 'HELD', 3006));
  const h = await f.start(null);
  await f.receive(h, msg('S1'));
  await f.receive(h, msg('S2'));
  await until(() => f.stateOf('S1') === 'CLAIMED' && f.stateOf('S2') === 'HELD', 'S1 CLAIMED, S2 HELD');
  await tick(f.clock, 45_000);
  await until(() => f.logs.some((e) => e.event === 'shadow_suppressed' && e.what === 'holding'), 'holding suppressed');
  f.core.push({ items: [{ id: 21, chat_jid: CHAT, kind: 'reply', reply_to: 'S1', text: 'Booked' }], next_cursor: 'c1' });
  await until(() => f.logs.some((e) => e.event === 'shadow_suppressed' && e.what === 'outbox'), 'row suppressed');
  await settle();

  assert.equal(f.gowa.calls.length, 0, 'zero GOWA calls');
  assert.equal(f.core.acks().length, 0, 'no ack');
  assert.equal(await readFile(join(f.dir, 'shadow_suppressed.log'), 'utf8'), '21\n');
  assert.deepEqual(
    f.logs.filter((e) => e.event.startsWith('shadow_')),
    [
      { event: 'shadow_suppressed', what: 'eyes', msg_id: 'S1' },
      { event: 'shadow_suppressed', what: 'holding', msg_id: 'S2' },
      { event: 'shadow_suppressed', what: 'outbox', outbox_id: 21, kind: 'reply' },
    ],
  );
  assert.ok((await readFile(join(f.dir, 'holding.log'), 'utf8')).includes('"S2"'), 'holding mark still written');
  await h.stop();
});

test('live shadow: a logged row is never sent after sends are turned on; a new row is', async () => {
  const f = await fixture();
  const h = await f.start(false);
  f.core.push({
    items: [
      { id: 31, chat_jid: CHAT, kind: 'reply', reply_to: null, text: 'old' },
      { id: 32, chat_jid: CHAT, kind: 'query_escalate', reply_to: null, text: 'q?', attempt_no: 1, lease_remaining_ms: 1000 },
    ],
    next_cursor: 'c1',
  });
  await until(() => f.logs.filter((e) => e.event === 'shadow_suppressed').length === 2, 'two suppressed');
  await h.stop();

  const h2 = await f.start(true);
  f.core.push({
    items: [
      { id: 31, chat_jid: CHAT, kind: 'reply', reply_to: null, text: 'old' },
      { id: 33, chat_jid: CHAT, kind: 'reply', reply_to: null, text: 'new' },
    ],
    next_cursor: 'c2',
  });
  await until(() => f.core.acks().length === 1, 'ack of the new row');
  await settle();
  assert.deepEqual(
    f.gowa.calls.map((c) => c.text),
    ['new'],
  );
  assert.equal(f.core.acks()[0].path, '/v1/wa/outbox/33/ack');
  assert.ok(f.logs.some((e) => e.event === 'shadow_skipped' && e.outbox_id === 31));
  assert.equal(await readFile(join(f.dir, 'shadow_suppressed.log'), 'utf8'), '31\n32\n');
  await h2.stop();
});

test('live shadow: a failed log write still keeps the row from GOWA (shadow_log_failed)', async () => {
  const f = await fixture();
  let failWrites = false;
  const faultFs: QueueFs = {
    ...fastFs,
    open: (async (path: string, flags?: string) => {
      const handle = await fastFs.open(path, flags);
      if (failWrites && path.endsWith('shadow_suppressed.log')) {
        handle.write = (async () => {
          throw Object.assign(new Error('no space'), { code: 'ENOSPC' });
        }) as typeof handle.write;
      }
      return handle;
    }) as QueueFs['open'],
  };
  const r = await startLive({ coreBaseUrl: BASE, tokenFile: f.tokenFile }, { ...f.deps(), stateFs: faultFs });
  assert.ok(r.ok, JSON.stringify(r));
  failWrites = true;
  f.core.push({ items: [{ id: 41, chat_jid: CHAT, kind: 'reply', reply_to: null, text: 'x' }], next_cursor: null });
  await until(() => f.logs.some((e) => e.event === 'shadow_log_failed'), 'shadow_log_failed');
  await settle();
  assert.deepEqual(
    f.logs.find((e) => e.event === 'shadow_log_failed'),
    { event: 'shadow_log_failed', outbox_id: 41, code: 'ENOSPC' },
  );
  assert.equal(f.gowa.calls.length, 0);
  assert.equal(f.core.acks().length, 0);
  await r.value.stop();
});
