// U1.86 tests. All time comes from FakeClock and the store is a recording mock,
// so nothing waits in real time. No core mock exists anywhere in this file.
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { FakeClock, SystemClock, type Clock } from '../../src/clock.ts';
import {
  HOLDING_DELAY_MS,
  T1_FUTURE_TOLERANCE_MS,
  TimerClock,
  type HoldingDue,
  type HoldingStore,
  type PendingEntry,
  type TimerClockError,
} from '../../src/timer_clock/index.ts';

const T = 1_795_000_000_000;

class MockStore implements HoldingStore {
  readonly log: string[];
  readonly marks: string[] = [];
  entries: PendingEntry[];
  failWrites = false;

  constructor(entries: PendingEntry[], log: string[]) {
    this.entries = entries;
    this.log = log;
  }

  async listPending(): Promise<PendingEntry[]> {
    return this.entries.map((e) => ({ ...e }));
  }

  async markHoldingDue(msgId: string): Promise<void> {
    if (this.failWrites) {
      this.log.push(`markFailed:${msgId}`);
      throw new Error('disk full');
    }
    this.marks.push(msgId);
    this.log.push(`mark:${msgId}`);
  }
}

interface Rig {
  clock: FakeClock;
  store: MockStore;
  timer: TimerClock;
  due: HoldingDue[];
  errors: TimerClockError[];
  log: string[];
}

function rig(startWallMs: number, entries: PendingEntry[] = [], log: string[] = []): Rig {
  const clock = new FakeClock(startWallMs);
  const store = new MockStore(entries, log);
  const due: HoldingDue[] = [];
  const errors: TimerClockError[] = [];
  const timer = new TimerClock({
    clock,
    store,
    onHoldingDue: (d) => {
      due.push(d);
      log.push(`due:${d.msgId}`);
    },
    onError: (e) => {
      errors.push(e);
    },
  });
  return { clock, store, timer, due, errors, log };
}

function entry(over: Partial<PendingEntry> = {}): PendingEntry {
  return { msgId: 'm1', chatJid: 'g1@g.us', t1Ms: T, holdingMarked: false, ...over };
}

test('timer_clock AT-FR-11-a: holding due at t1 + 45 s, not before; cancel stops it', async () => {
  const r = rig(T);
  assert.equal(HOLDING_DELAY_MS, 45_000);
  assert.deepEqual(r.timer.arm(entry()), { ok: true });

  await r.clock.advance(44_999);
  assert.equal(r.due.length, 0);
  assert.equal(r.store.marks.length, 0);

  await r.clock.advance(1);
  assert.deepEqual(r.due, [{ msgId: 'm1', chatJid: 'g1@g.us' }]);
  assert.deepEqual(r.log, ['mark:m1', 'due:m1']);

  await r.clock.advance(60_000);
  assert.equal(r.due.length, 1);

  const c = rig(T);
  assert.deepEqual(c.timer.arm(entry()), { ok: true });
  await c.clock.advance(30_000);
  c.timer.cancel('m1');
  await c.clock.advance(30_001);
  assert.equal(c.due.length, 0);
  assert.equal(c.store.marks.length, 0);
});

test('timer_clock AT-FR-76-a: core-independent, restart re-arms from stored t1, fires once', async () => {
  // (a) No core mock exists; the timer still fires at t1 + 45 s.
  const a = rig(T);
  a.timer.arm(entry());
  await a.clock.advance(45_000);
  assert.equal(a.due.length, 1);

  // (b) Restart at t1 + 20 s: fires at t1 + 45 s, not restart + 45 s.
  const b = rig(T + 20_000, [entry()]);
  await b.timer.start();
  await b.clock.advance(24_999);
  assert.equal(b.due.length, 0);
  await b.clock.advance(1);
  assert.equal(b.due.length, 1);
  await b.clock.advance(45_000);
  assert.equal(b.due.length, 1);

  // (c) Restart at t1 + 50 s: already past due, fires within advance(0).
  const c = rig(T + 50_000, [entry()]);
  await c.timer.start();
  await c.clock.advance(0);
  assert.deepEqual(c.due, [{ msgId: 'm1', chatJid: 'g1@g.us' }]);

  // (d) Already marked: never fires, never written.
  const d = rig(T + 50_000, [entry({ holdingMarked: true })]);
  await d.timer.start();
  await d.clock.advance(120_000);
  assert.equal(d.due.length, 0);
  assert.equal(d.store.marks.length, 0);
  assert.deepEqual(d.timer.arm(entry({ holdingMarked: true })), { ok: true });
  await d.clock.advance(120_000);
  assert.equal(d.due.length, 0);

  // (e) Same msgId armed twice: exactly one call.
  const e = rig(T);
  e.timer.arm(entry());
  await e.clock.advance(10_000);
  e.timer.arm(entry());
  await e.clock.advance(100_000);
  assert.equal(e.due.length, 1);
  assert.equal(e.store.marks.length, 1);
});

test('timer_clock_implements_port_against_mock', async () => {
  // Compile-time: both clocks satisfy Clock.
  const sys: Clock = new SystemClock();
  const fake: Clock = new FakeClock(T);
  assert.equal(typeof sys.nowUtcMs(), 'number');
  assert.ok(sys.monotonicMs() >= 0);
  assert.equal(fake.nowUtcMs(), T);

  // SystemClock: an already-due or aborted sleep settles without a real wait.
  await sys.sleepUntil(0);
  const ac = new AbortController();
  ac.abort();
  await sys.sleepUntil(sys.monotonicMs() + 3_600_000, ac.signal);

  // FakeClock: set moves wall only; advance moves both.
  const clock = new FakeClock(T);
  clock.set(T + 5_000);
  assert.equal(clock.nowUtcMs(), T + 5_000);
  assert.equal(clock.monotonicMs(), 0);
  await clock.advance(1_000);
  assert.equal(clock.nowUtcMs(), T + 6_000);
  assert.equal(clock.monotonicMs(), 1_000);

  // Sleepers wake in deadline order, each seeing its own deadline as now.
  const woke: string[] = [];
  const sleep = (name: string, at: number): void => {
    void clock.sleepUntil(at).then(() => woke.push(`${name}@${clock.monotonicMs()}`));
  };
  sleep('c', 4_000);
  sleep('a', 2_000);
  sleep('b', 3_000);
  await clock.advance(1_500);
  assert.deepEqual(woke, ['a@2000']);
  await clock.advance(10_000);
  assert.deepEqual(woke, ['a@2000', 'b@3000', 'c@4000']);
  assert.equal(clock.monotonicMs(), 12_500);

  // An aborted fake sleeper settles at abort time, not at its deadline.
  const fac = new AbortController();
  const settledAt: number[] = [];
  void clock.sleepUntil(clock.monotonicMs() + 1_000, fac.signal).then(() => {
    settledAt.push(clock.monotonicMs());
  });
  fac.abort();
  await clock.advance(5_000);
  assert.deepEqual(settledAt, [12_500]);

  // Timer end to end against the mock store: two entries, stop() cancels the rest.
  const r = rig(T, [entry({ msgId: 'x', t1Ms: T - 40_000 }), entry({ msgId: 'y', t1Ms: T })]);
  await r.timer.start();
  await r.clock.advance(5_000);
  assert.deepEqual(r.due, [{ msgId: 'x', chatJid: 'g1@g.us' }]);
  r.timer.stop();
  r.timer.cancel('x');
  r.timer.cancel('unknown');
  await r.clock.advance(100_000);
  assert.deepEqual(r.store.marks, ['x']);
  assert.equal(r.errors.length, 0);
});

test('timer_clock_errors_typed_zero_writes', async () => {
  const bad: unknown[] = [
    entry({ msgId: '' }),
    { chatJid: 'g1@g.us', t1Ms: T, holdingMarked: false },
    { msgId: 'm1', t1Ms: T, holdingMarked: false },
    entry({ t1Ms: Number.NaN }),
    entry({ t1Ms: Number.POSITIVE_INFINITY }),
    entry({ t1Ms: T + T1_FUTURE_TOLERANCE_MS + 1 }),
    null,
  ];
  for (const input of bad) {
    const r = rig(T);
    const res = r.timer.arm(input as PendingEntry);
    assert.equal(res.ok, false, JSON.stringify(input));
    assert.equal(res.ok === false && res.error.code, 'INVALID_INPUT');
    await r.clock.advance(200_000);
    assert.equal(r.due.length, 0);
    assert.equal(r.store.marks.length, 0);
    assert.equal(r.errors.length, 0);
  }

  // t1 exactly at the tolerance is still accepted.
  const edge = rig(T);
  assert.deepEqual(edge.timer.arm(entry({ t1Ms: T + T1_FUTURE_TOLERANCE_MS })), { ok: true });

  // Store write rejects: no holding call, typed error, entry stays eligible.
  const r = rig(T, [entry()]);
  r.store.failWrites = true;
  await r.timer.start();
  await r.clock.advance(45_000);
  assert.equal(r.due.length, 0);
  assert.equal(r.store.marks.length, 0);
  assert.equal(r.errors.length, 1);
  assert.equal(r.errors[0]?.code, 'STORE_WRITE_FAILED');
  assert.equal(r.errors[0]?.msgId, 'm1');
  await r.clock.advance(100_000);
  assert.equal(r.errors.length, 1);

  // A later start() against a store that now succeeds fires it once.
  r.store.failWrites = false;
  await r.timer.start();
  await r.clock.advance(0);
  await r.clock.advance(100_000);
  assert.deepEqual(r.due, [{ msgId: 'm1', chatJid: 'g1@g.us' }]);
  assert.deepEqual(r.store.marks, ['m1']);
});
