import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { describe, it } from 'node:test';

import { FakeClock } from '../../src/clock.ts';
import {
  createOutboxSender,
  DM_GLOBAL_MAX,
  DM_PER_RECIPIENT_MAX,
  DM_WINDOW_MS,
  MAX_IN_FLIGHT,
  WAIT_MS,
} from '../../src/outbox_send/index.ts';
import type {
  CoreResult,
  GowaResult,
  OutboxError,
  Stamps,
  WaAck,
  WaOutboxPage,
} from '../../src/outbox_send/index.ts';

const FIXTURES = new URL('../../../contracts/fixtures/endpoints/', import.meta.url);
const fixture = (rel: string): unknown => JSON.parse(readFileSync(new URL(rel, FIXTURES), 'utf8'));
const pageFixture = fixture('getWaOutbox/response.json') as WaOutboxPage;
const ackFixture = fixture('ackWaOutbox/request.json') as WaAck;

const NOW = '2026-11-27T10:15:02Z';
const STAMPS: Stamps = { t0: '2026-11-27T10:15:00Z', t1: '2026-11-27T10:15:00.120Z' };

type Call =
  | { op: 'outbox'; cursor: string | null; waitMs: number }
  | { op: 'ack'; id: number; body: WaAck; key: string }
  | { op: 'text'; chat: string; text: string; quote: string | null }
  | { op: 'react'; chat: string; msgId: string; emoji: string }
  | { op: 'file'; chat: string; docRef: string };

type OutboxReply = CoreResult<WaOutboxPage> | (() => Promise<CoreResult<WaOutboxPage>>);
type AckReply = (id: number) => CoreResult<null> | Promise<CoreResult<null>>;
type SendReply = (call: Call) => GowaResult | Promise<GowaResult>;

const ok = <T>(value: T): CoreResult<T> => ({ ok: true, value });
const coreErr = (code: string, num: number): CoreResult<never> => ({ ok: false, error: { code, num } });
const EMPTY: CoreResult<WaOutboxPage> = ok({ items: [], next_cursor: null });

function harness(o: {
  pages: OutboxReply[];
  ack?: AckReply;
  send?: SendReply;
  stamps?: (key: string) => Stamps | null;
  onOutbox?: (n: number) => void;
  monotonic?: { monotonicMs(): number };
}) {
  const calls: Call[] = [];
  let polls = 0;
  let sends = 0;
  const send = async (c: Call): Promise<GowaResult> => {
    calls.push(c);
    sends += 1;
    return o.send ? o.send(c) : { ok: true, gowa_msg_id: `G${sends}` };
  };
  const sender = createOutboxSender({
    core: {
      outbox: async (cursor, waitMs) => {
        calls.push({ op: 'outbox', cursor, waitMs });
        polls += 1;
        o.onOutbox?.(polls);
        const r = o.pages.shift() ?? EMPTY;
        return typeof r === 'function' ? r() : r;
      },
      ack: async (id, body, key) => {
        calls.push({ op: 'ack', id, body, key });
        return o.ack ? o.ack(id) : ok(null);
      },
    },
    gowa: {
      sendText: (chat, text, quote) => send({ op: 'text', chat, text, quote }),
      sendReact: (chat, msgId, emoji) => send({ op: 'react', chat, msgId, emoji }),
      sendFile: (chat, docRef) => send({ op: 'file', chat, docRef }),
    },
    clock: { now: () => NOW },
    monotonic: o.monotonic ?? { monotonicMs: () => 0 },
    stamps: { lookup: async (key) => (o.stamps ? o.stamps(key) : STAMPS) },
  });
  return { sender, calls };
}

const ops = (calls: Call[]): string[] => calls.map((c) => (c.op === 'ack' ? `ack:${c.id}` : c.op));

function deferred<T>() {
  let resolve!: (v: T) => void;
  const promise = new Promise<T>((r) => {
    resolve = r;
  });
  return { promise, resolve };
}

const tick = () => new Promise<void>((r) => setImmediate(r));

describe('outbox_send_implements_port_against_mock', () => {
  it('sends the getWaOutbox fixture as a quoted reply, then acks it', async () => {
    const { sender, calls } = harness({ pages: [ok(pageFixture)], send: () => ({ ok: true, gowa_msg_id: ackFixture.gowa_msg_id }) });
    const r = await sender.pollOnce(null);
    assert.deepEqual(r, { ok: true, cursor: null, errors: [] });
    assert.deepEqual(calls, [
      { op: 'outbox', cursor: null, waitMs: 25000 },
      { op: 'text', chat: '120363000000000000@g.us', text: 'Booked T-0101', quote: '3EB0A1B2C3D4' },
      { op: 'ack', id: 1, body: ackFixture, key: '1' },
    ]);
    const ack = calls[2] as Extract<Call, { op: 'ack' }>;
    assert.deepEqual(Object.keys(ack.body).sort(), Object.keys(ackFixture).sort());
    assert.deepEqual(Object.keys(ack.body).sort(), ['gowa_msg_id', 'sent_at', 't0', 't1', 't7']);
    assert.equal(ack.body.sent_at, ack.body.t7);
  });

  it('looks up stamps by claim_key, else by reply_to', async () => {
    const keys: string[] = [];
    const { sender } = harness({
      pages: [
        ok({
          items: [
            { id: 1, chat_jid: 'a@g.us', kind: 'reply', reply_to: 'R1', text: 'x', claim_key: 'wa:R1' },
            { id: 2, chat_jid: 'b@g.us', kind: 'reply', reply_to: 'R2', text: 'y' },
          ],
          next_cursor: null,
        }),
      ],
      stamps: (k) => {
        keys.push(k);
        return STAMPS;
      },
    });
    await sender.pollOnce(null);
    assert.deepEqual(keys.sort(), ['R2', 'wa:R1']);
  });

  it('long-polls with wait_ms 25000, follows next_cursor, keeps the last cursor on null', async () => {
    const { sender, calls } = harness({
      pages: [ok({ items: [], next_cursor: 'c2' }), EMPTY, ok({ items: [], next_cursor: 'c3' })],
    });
    assert.equal(WAIT_MS, 25000);
    let r = await sender.pollOnce(null);
    assert.deepEqual(r, { ok: true, cursor: 'c2', errors: [] });
    r = await sender.pollOnce(r.ok ? r.cursor : null);
    assert.deepEqual(r, { ok: true, cursor: 'c2', errors: [] });
    r = await sender.pollOnce(r.ok ? r.cursor : null);
    assert.deepEqual(r, { ok: true, cursor: 'c3', errors: [] });
    assert.deepEqual(
      calls.map((c) => (c.op === 'outbox' ? c.cursor : c.op)),
      [null, 'c2', 'c2'],
    );
    for (const c of calls) if (c.op === 'outbox') assert.ok(c.waitMs <= 25000);
  });

  it('run polls again straight after an empty page, with no timer in between', async () => {
    const ac = new AbortController();
    let timeoutFired = false;
    let immediateFired = false;
    setTimeout(() => (timeoutFired = true), 0);
    setImmediate(() => (immediateFired = true));
    const seen: Array<[boolean, boolean]> = [];
    const { sender, calls } = harness({
      pages: [EMPTY, ok({ items: [], next_cursor: 'c2' }), EMPTY],
      onOutbox: (n) => {
        seen.push([timeoutFired, immediateFired]);
        if (n === 3) ac.abort();
      },
    });
    const done = await sender.run({ signal: ac.signal });
    assert.deepEqual(done, { cursor: 'c2' });
    assert.deepEqual(
      calls.map((c) => (c.op === 'outbox' ? [c.cursor, c.waitMs] : c.op)),
      [
        [null, 25000],
        [null, 25000],
        ['c2', 25000],
      ],
    );
    assert.deepEqual(seen, [
      [false, false],
      [false, false],
      [false, false],
    ]);
  });

  it('run returns at once when the signal is already aborted', async () => {
    const ac = new AbortController();
    ac.abort();
    const { sender, calls } = harness({ pages: [] });
    assert.deepEqual(await sender.run({ signal: ac.signal }), { cursor: null });
    assert.deepEqual(calls, []);
  });

  it('run hands per-item errors to onErrors and keeps polling', async () => {
    const ac = new AbortController();
    const got: OutboxError[][] = [];
    const { sender } = harness({
      pages: [ok({ items: [{ id: 4, chat_jid: 'a@g.us', kind: 'file', reply_to: null, doc_ref: 'd' }], next_cursor: null })],
      send: () => ({ ok: false, message: 'down' }),
      onOutbox: (n) => {
        if (n === 2) ac.abort();
      },
    });
    const done = await sender.run({ signal: ac.signal, onErrors: (e) => got.push(e) });
    assert.deepEqual(done, { cursor: null });
    assert.equal(got.length, 1);
    assert.deepEqual(got[0]?.map((e) => [e.code, e.num, e.source, e.outbox_id]), [['INTERNAL', 9001, 'gowa', 4]]);
  });

  it('keeps per-chat order for reply_to items, and does not hold back others', async () => {
    const gate = new Map<string, ReturnType<typeof deferred<GowaResult>>>();
    const started: string[] = [];
    const { sender } = harness({
      pages: [
        ok({
          items: [
            { id: 1, chat_jid: 'a@g.us', kind: 'reply', reply_to: 'm1', text: 'first' },
            { id: 2, chat_jid: 'a@g.us', kind: 'react', reply_to: 'm2', emoji: 'E' },
            { id: 3, chat_jid: 'b@g.us', kind: 'reply', reply_to: 'm3', text: 'other chat' },
            { id: 4, chat_jid: 'a@g.us', kind: 'reply', reply_to: null, claim_key: 'k', text: 'no dep' },
          ],
          next_cursor: null,
        }),
      ],
      send: (c) => {
        const tag = c.op === 'text' ? c.text : c.op;
        started.push(tag);
        const d = deferred<GowaResult>();
        gate.set(tag, d);
        return d.promise;
      },
    });
    const run = sender.pollOnce(null);
    await tick();
    assert.deepEqual(started.sort(), ['first', 'no dep', 'other chat']);
    gate.get('other chat')?.resolve({ ok: true, gowa_msg_id: 'g3' });
    gate.get('no dep')?.resolve({ ok: true, gowa_msg_id: 'g4' });
    await tick();
    assert.ok(!started.includes('react'), 'second reply_to item waits for the first');
    gate.get('first')?.resolve({ ok: true, gowa_msg_id: 'g1' });
    await tick();
    assert.ok(started.includes('react'), 'second starts after the first settles');
    gate.get('react')?.resolve({ ok: true, gowa_msg_id: 'g2' });
    assert.deepEqual(await run, { ok: true, cursor: null, errors: [] });
  });

  it('never has more than 16 sends in flight', async () => {
    assert.equal(MAX_IN_FLIGHT, 16);
    let inFlight = 0;
    let peak = 0;
    const items = Array.from({ length: 40 }, (_, i) => ({
      id: i + 1,
      chat_jid: `c${i}@g.us`,
      kind: 'reply' as const,
      reply_to: null,
      claim_key: `wa:${i}`,
      text: `t${i}`,
    }));
    const { sender, calls } = harness({
      pages: [ok({ items, next_cursor: 'n' })],
      send: async () => {
        inFlight += 1;
        peak = Math.max(peak, inFlight);
        await tick();
        inFlight -= 1;
        return { ok: true, gowa_msg_id: 'g' };
      },
    });
    const r = await sender.pollOnce(null);
    assert.deepEqual(r, { ok: true, cursor: 'n', errors: [] });
    assert.equal(peak, 16);
    assert.equal(calls.filter((c) => c.op === 'ack').length, 40);
  });

  it('starts the next poll only after every item on the page has settled', async () => {
    const ac = new AbortController();
    const d = deferred<GowaResult>();
    let settled = false;
    const { sender, calls } = harness({
      pages: [ok({ items: [{ id: 9, chat_jid: 'a@g.us', kind: 'file', reply_to: null, claim_key: 'k', doc_ref: 'doc' }], next_cursor: null })],
      send: () => d.promise.then((v) => ((settled = true), v)),
      onOutbox: (n) => {
        if (n === 2) {
          assert.ok(settled);
          ac.abort();
        }
      },
    });
    const done = sender.run({ signal: ac.signal });
    await tick();
    assert.equal(calls.filter((c) => c.op === 'outbox').length, 1);
    d.resolve({ ok: true, gowa_msg_id: 'g' });
    assert.deepEqual(await done, { cursor: null });
    assert.deepEqual(ops(calls), ['outbox', 'file', 'ack:9', 'outbox']);
  });
});

describe('AT-FR-11-a outbox_send', () => {
  it('sends the holding text exactly as given, then acks once', async () => {
    const text = 'Still checking this one ... Q-001 ... will reply shortly';
    const { sender, calls } = harness({
      pages: [ok({ items: [{ id: 7, chat_jid: 'x@s.whatsapp.net', kind: 'holding', reply_to: 'W1', text, claim_key: 'wa:W1' }], next_cursor: 'h1' })],
    });
    assert.deepEqual(await sender.pollOnce(null), { ok: true, cursor: 'h1', errors: [] });
    assert.deepEqual(calls, [
      { op: 'outbox', cursor: null, waitMs: 25000 },
      { op: 'text', chat: 'x@s.whatsapp.net', text, quote: 'W1' },
      { op: 'ack', id: 7, body: { gowa_msg_id: 'G1', sent_at: NOW, t0: STAMPS.t0, t1: STAMPS.t1, t7: NOW }, key: '7' },
    ]);
  });
});

describe('AT-FR-110-a outbox_send', () => {
  it('reply and holding items never react', async () => {
    const { sender, calls } = harness({
      pages: [
        ok({
          items: [
            { id: 1, chat_jid: 'a@g.us', kind: 'reply', reply_to: 'X', text: 'Booked' },
            { id: 2, chat_jid: 'b@g.us', kind: 'holding', reply_to: 'Y', text: 'Q-002' },
            { id: 3, chat_jid: 'c@g.us', kind: 'reply', reply_to: null, claim_key: 'k', text: 'plain' },
          ],
          next_cursor: null,
        }),
      ],
    });
    await sender.pollOnce(null);
    assert.equal(calls.filter((c) => c.op === 'react').length, 0);
    assert.equal(calls.filter((c) => c.op === 'ack').length, 3);
  });

  it('a react item sends its own emoji on reply_to, then acks', async () => {
    const thumbs = String.fromCodePoint(0x1f44d);
    const { sender, calls } = harness({
      pages: [ok({ items: [{ id: 5, chat_jid: 'a@g.us', kind: 'react', reply_to: 'X', emoji: thumbs }], next_cursor: null })],
    });
    await sender.pollOnce(null);
    assert.deepEqual(calls, [
      { op: 'outbox', cursor: null, waitMs: 25000 },
      { op: 'react', chat: 'a@g.us', msgId: 'X', emoji: thumbs },
      { op: 'ack', id: 5, body: { gowa_msg_id: 'G1', sent_at: NOW, t0: STAMPS.t0, t1: STAMPS.t1, t7: NOW }, key: '5' },
    ]);
  });
});

describe('outbox_send_errors_typed_zero_writes', () => {
  const brief = (e: OutboxError) => [e.code, e.num, e.source, e.outbox_id];

  for (const [http, code, num] of [
    [401, 'UNAUTHORIZED', 1005],
    [422, 'VALIDATION', 1001],
    [500, 'INTERNAL', 9001],
    [503, 'BUSY', 3004],
  ] as const) {
    it(`core outbox ${http} ${code}: no send, no ack, cursor kept, run resolves with it`, async () => {
      const once = harness({ pages: [coreErr(code, num)] });
      const r = await once.sender.pollOnce('c1');
      assert.equal(r.ok, false);
      assert.deepEqual(!r.ok && brief(r.error), [code, num, 'core', undefined]);
      assert.deepEqual(ops(once.calls), ['outbox']);

      const ac = new AbortController();
      const looped = harness({ pages: [ok({ items: [], next_cursor: 'c5' }), coreErr(code, num), EMPTY] });
      const done = await looped.sender.run({ signal: ac.signal });
      assert.equal(done.cursor, 'c5');
      assert.deepEqual(done.error && brief(done.error), [code, num, 'core', undefined]);
      assert.deepEqual(
        looped.calls.map((c) => (c.op === 'outbox' ? c.cursor : c.op)),
        [null, 'c5'],
      );
    });
  }

  const good = { id: 1, chat_jid: 'a@g.us', kind: 'reply', reply_to: null, text: 'ok' };
  for (const [name, bad] of [
    ['unknown kind', { id: 2, chat_jid: 'a@g.us', kind: 'sticker', reply_to: null, text: 'x' }],
    ['react without reply_to', { id: 2, chat_jid: 'a@g.us', kind: 'react', reply_to: null, emoji: 'E' }],
    ['file without doc_ref', { id: 2, chat_jid: 'a@g.us', kind: 'file', reply_to: null }],
    ['reply without text', { id: 2, chat_jid: 'a@g.us', kind: 'reply', reply_to: null }],
    ['react without emoji', { id: 2, chat_jid: 'a@g.us', kind: 'react', reply_to: 'X' }],
    ['id 0', { id: 0, chat_jid: 'a@g.us', kind: 'reply', reply_to: null, text: 'x' }],
    ['id not an integer', { id: 1.5, chat_jid: 'a@g.us', kind: 'reply', reply_to: null, text: 'x' }],
    ['missing reply_to', { id: 2, chat_jid: 'a@g.us', kind: 'reply', text: 'x' }],
    ['empty chat_jid', { id: 2, chat_jid: '', kind: 'reply', reply_to: null, text: 'x' }],
    ['unknown key', { id: 2, chat_jid: 'a@g.us', kind: 'reply', reply_to: null, text: 'x', extra: 1 }],
  ] as const) {
    it(`malformed page (${name}): VALIDATION 1001, nothing sent or acked, cursor kept`, async () => {
      const page = { items: [good, bad], next_cursor: 'c9' } as unknown as WaOutboxPage;
      const { sender, calls } = harness({ pages: [ok(page)] });
      const r = await sender.pollOnce('c1');
      assert.equal(r.ok, false);
      assert.deepEqual(!r.ok && brief(r.error), ['VALIDATION', 1001, 'page', undefined]);
      assert.deepEqual(ops(calls), ['outbox']);
    });
  }

  it('malformed page shape (no next_cursor): VALIDATION 1001', async () => {
    const { sender, calls } = harness({ pages: [ok({ items: [] } as unknown as WaOutboxPage)] });
    const r = await sender.pollOnce(null);
    assert.deepEqual(!r.ok && brief(r.error), ['VALIDATION', 1001, 'page', undefined]);
    assert.deepEqual(ops(calls), ['outbox']);
  });

  it('a GOWA send fails: INTERNAL 9001, no ack for it, the rest still sent and acked', async () => {
    const { sender, calls } = harness({
      pages: [
        ok({
          items: [
            { id: 1, chat_jid: 'a@g.us', kind: 'reply', reply_to: null, claim_key: 'k', text: 'one' },
            { id: 2, chat_jid: 'b@g.us', kind: 'file', reply_to: null, claim_key: 'k', doc_ref: 'd2' },
            { id: 3, chat_jid: 'c@g.us', kind: 'reply', reply_to: null, claim_key: 'k', text: 'three' },
          ],
          next_cursor: 'n1',
        }),
      ],
      send: (c) => (c.op === 'file' ? { ok: false, message: 'gowa 500' } : { ok: true, gowa_msg_id: 'g' }),
    });
    const r = await sender.pollOnce(null);
    assert.ok(r.ok);
    assert.equal(r.cursor, 'n1');
    assert.deepEqual(r.errors.map(brief), [['INTERNAL', 9001, 'gowa', 2]]);
    assert.deepEqual(ops(calls).sort(), ['ack:1', 'ack:3', 'file', 'outbox', 'text', 'text']);
  });

  it('stamps are missing: INTERNAL 9001 from stamps, no ack', async () => {
    const { sender, calls } = harness({
      pages: [ok({ items: [{ id: 3, chat_jid: 'a@g.us', kind: 'reply', reply_to: 'R', text: 'x' }], next_cursor: null })],
      stamps: () => null,
    });
    const r = await sender.pollOnce(null);
    assert.ok(r.ok);
    assert.deepEqual(r.errors.map(brief), [['INTERNAL', 9001, 'stamps', 3]]);
    assert.deepEqual(ops(calls), ['outbox', 'text']);
  });

  const postOnly = { id: 3, chat_jid: 'a@g.us', kind: 'reply' as const, reply_to: null, text: 'x' };
  const postOnlyAck: WaAck = { gowa_msg_id: 'G9', sent_at: NOW, t0: NOW, t1: NOW, t7: NOW };
  const throws = () => {
    throw new Error('boom');
  };

  it('a post-only item (no claim_key, no reply_to) is acked with its sent id and the send time, no stamps lookup', async () => {
    let lookups = 0;
    const { sender, calls } = harness({
      pages: [ok({ items: [postOnly], next_cursor: null })],
      send: () => ({ ok: true, gowa_msg_id: 'G9' }),
      stamps: () => {
        lookups += 1;
        return null;
      },
    });
    const r = await sender.pollOnce(null);
    assert.deepEqual(r, { ok: true, cursor: null, errors: [] });
    assert.deepEqual(ops(calls), ['outbox', 'text', 'ack:3']);
    const ack = calls[2] as Extract<Call, { op: 'ack' }>;
    assert.deepEqual([ack.body, ack.key], [postOnlyAck, '3']);
    assert.equal(lookups, 0);
  });

  it('a post-only item whose send fails or throws: one gowa error, no ack', async () => {
    for (const send of [(): GowaResult => ({ ok: false, message: 'gowa 500' }), throws]) {
      const { sender, calls } = harness({ pages: [ok({ items: [postOnly], next_cursor: null })], send, stamps: throws });
      const r = await sender.pollOnce(null);
      assert.deepEqual(r.ok && r.errors.map(brief), [['INTERNAL', 9001, 'gowa', 3]]);
      assert.deepEqual(ops(calls), ['outbox', 'text']);
    }
  });

  it('a post-only ack that fails (503 or throw) is re-acked next poll with the same body and key; a re-served item is not re-sent', async () => {
    const failures: AckReply[] = [() => coreErr('BUSY', 3004) as CoreResult<null>, throws];
    for (const fail of failures) {
      // Not re-served: the next poll's retry succeeds.
      let acks = 0;
      const once = harness({
        pages: [ok({ items: [postOnly], next_cursor: null }), EMPTY],
        send: () => ({ ok: true, gowa_msg_id: 'G9' }),
        stamps: throws,
        ack: (id) => (++acks === 1 ? fail(id) : ok(null)),
      });
      let r = await once.sender.pollOnce(null);
      assert.deepEqual(r.ok && r.errors.map(brief).map((e) => [e[2], e[3]]), [['core', 3]]);
      r = await once.sender.pollOnce(null);
      assert.deepEqual(r, { ok: true, cursor: null, errors: [] });
      assert.deepEqual(ops(once.calls), ['outbox', 'text', 'ack:3', 'ack:3', 'outbox']);
      for (const a of once.calls.filter((c) => c.op === 'ack')) assert.deepEqual([a.body, a.key], [postOnlyAck, '3']);

      // Re-served while still pending: acked again, never sent again.
      let acks2 = 0;
      const again = harness({
        pages: [ok({ items: [postOnly], next_cursor: null }), ok({ items: [postOnly], next_cursor: null })],
        send: () => ({ ok: true, gowa_msg_id: 'G9' }),
        stamps: throws,
        ack: (id) => (++acks2 <= 2 ? fail(id) : ok(null)),
      });
      r = await again.sender.pollOnce(null);
      assert.ok(r.ok);
      r = await again.sender.pollOnce(null);
      assert.deepEqual(r.ok && r.errors.map(brief).map((e) => [e[2], e[3]]), [['core', 3]]);
      assert.deepEqual(ops(again.calls), ['outbox', 'text', 'ack:3', 'ack:3', 'outbox', 'ack:3']);
      for (const a of again.calls.filter((c) => c.op === 'ack')) assert.deepEqual([a.body, a.key], [postOnlyAck, '3']);
      assert.equal(again.calls.filter((c) => c.op === 'text').length, 1);
    }
  });

  it('an ack fails with 503: retried next poll with the same body and key; a re-served item is acked without a resend', async () => {
    const item = { id: 8, chat_jid: 'a@g.us', kind: 'reply' as const, reply_to: 'R', text: 'x' };
    const busy = coreErr('BUSY', 3004) as CoreResult<null>;
    const ackReplies = (seq: CoreResult<null>[]): AckReply => () => seq.shift() ?? ok(null);

    const { sender, calls } = harness({
      pages: [ok({ items: [item], next_cursor: null }), EMPTY, EMPTY],
      ack: ackReplies([busy, busy, ok(null)]),
    });
    let r = await sender.pollOnce(null);
    assert.ok(r.ok);
    assert.deepEqual(r.errors.map(brief), [['BUSY', 3004, 'core', 8]]);
    r = await sender.pollOnce(null);
    assert.ok(r.ok);
    assert.deepEqual(r.errors.map(brief), [['BUSY', 3004, 'core', 8]]);
    r = await sender.pollOnce(null);
    assert.deepEqual(r, { ok: true, cursor: null, errors: [] });
    assert.deepEqual(ops(calls), ['outbox', 'text', 'ack:8', 'ack:8', 'outbox', 'ack:8', 'outbox']);
    const ackCalls = calls.filter((c) => c.op === 'ack');
    for (const a of ackCalls) assert.deepEqual([a.body, a.key], [ackCalls[0]?.body, '8']);

    const again = harness({
      pages: [ok({ items: [item], next_cursor: null }), ok({ items: [item], next_cursor: null }), EMPTY],
      ack: ackReplies([busy, busy, ok(null)]),
    });
    r = await again.sender.pollOnce(null);
    assert.deepEqual(r.ok && r.errors.map(brief), [['BUSY', 3004, 'core', 8]]);
    r = await again.sender.pollOnce(null);
    assert.deepEqual(r.ok && r.errors.map(brief), [['BUSY', 3004, 'core', 8]]);
    r = await again.sender.pollOnce(null);
    assert.deepEqual(r, { ok: true, cursor: null, errors: [] });
    assert.deepEqual(ops(again.calls), ['outbox', 'text', 'ack:8', 'ack:8', 'outbox', 'ack:8', 'outbox']);
    const againAcks = again.calls.filter((c) => c.op === 'ack');
    for (const a of againAcks) assert.deepEqual([a.body, a.key], [againAcks[0]?.body, '8']);
    assert.equal(again.calls.filter((c) => c.op === 'text').length, 1);
  });

  it('a retried ack that returns 404 drops the pending entry', async () => {
    let acks = 0;
    const { sender, calls } = harness({
      pages: [ok({ items: [{ id: 6, chat_jid: 'a@g.us', kind: 'reply', reply_to: 'R', text: 'x' }], next_cursor: null })],
      ack: () => (++acks === 1 ? coreErr('BUSY', 3004) : coreErr('NOT_FOUND', 1003)),
    });
    await sender.pollOnce(null);
    let r = await sender.pollOnce(null);
    assert.deepEqual(r.ok && r.errors.map(brief), [['NOT_FOUND', 1003, 'core', 6]]);
    r = await sender.pollOnce(null);
    assert.deepEqual(r, { ok: true, cursor: null, errors: [] });
    assert.deepEqual(ops(calls), ['outbox', 'text', 'ack:6', 'ack:6', 'outbox', 'outbox']);
  });

  it('a throwing dependency becomes a typed INTERNAL error and pollOnce does not reject', async () => {
    const boom = () => {
      throw new Error('boom');
    };
    const coreThrows = harness({ pages: [() => Promise.reject(new Error('socket'))] });
    let r = await coreThrows.sender.pollOnce('c1');
    assert.deepEqual(!r.ok && brief(r.error), ['INTERNAL', 9001, 'core', undefined]);

    const item = { id: 2, chat_jid: 'a@g.us', kind: 'reply' as const, reply_to: 'R', text: 'x' };
    const gowaThrows = harness({ pages: [ok({ items: [item], next_cursor: null })], send: boom });
    r = await gowaThrows.sender.pollOnce(null);
    assert.deepEqual(r.ok && r.errors.map(brief), [['INTERNAL', 9001, 'gowa', 2]]);
    assert.deepEqual(ops(gowaThrows.calls), ['outbox', 'text']);

    const stampsThrow = harness({ pages: [ok({ items: [item], next_cursor: null })], stamps: boom });
    r = await stampsThrow.sender.pollOnce(null);
    assert.deepEqual(r.ok && r.errors.map(brief), [['INTERNAL', 9001, 'stamps', 2]]);
    assert.deepEqual(ops(stampsThrow.calls), ['outbox', 'text']);

    const ackThrows = harness({ pages: [ok({ items: [item], next_cursor: null })], ack: boom });
    r = await ackThrows.sender.pollOnce(null);
    assert.deepEqual(r.ok && r.errors.map(brief), [['INTERNAL', 9001, 'core', 2]]);

    const clockThrows = createOutboxSender({
      core: { outbox: async () => ok({ items: [item], next_cursor: null }), ack: async () => ok(null) },
      gowa: {
        sendText: async () => ({ ok: true, gowa_msg_id: 'g' }),
        sendReact: async () => ({ ok: true, gowa_msg_id: 'g' }),
        sendFile: async () => ({ ok: true, gowa_msg_id: 'g' }),
      },
      clock: { now: boom },
      monotonic: { monotonicMs: () => 0 },
      stamps: { lookup: async () => STAMPS },
    });
    r = await clockThrows.pollOnce(null);
    assert.deepEqual(r.ok && r.errors.map(brief), [['INTERNAL', 9001, 'gowa', 2]]);

    const ac = new AbortController();
    const runThrows = harness({ pages: [() => Promise.reject(new Error('socket'))] });
    const done = await runThrows.sender.run({ signal: ac.signal });
    assert.deepEqual(done.error && brief(done.error), ['INTERNAL', 9001, 'core', undefined]);
  });
});

describe('outbox_send_dm_send_limit (#964)', () => {
  type Item = WaOutboxPage['items'][number];
  const dm = (id: number, chat: string, kind: 'reply' | 'holding' = 'reply'): Item => ({
    id,
    chat_jid: chat,
    kind,
    reply_to: null,
    text: `t${id}`,
  });
  const page = (items: Item[]) => ok({ items, next_cursor: null });
  const limitErr = (id: number, why: 'recipient' | 'global'): OutboxError => ({
    code: 'BUSY',
    num: 3004,
    source: 'limit',
    outbox_id: id,
    message: `dm send limit: ${why}`,
  });
  const textsTo = (calls: Call[]) => calls.filter((c) => c.op === 'text').length;
  const acked = (calls: Call[]) => calls.flatMap((c) => (c.op === 'ack' ? [c.id] : []));

  it('sends and acks DM_PER_RECIPIENT_MAX replies to one DM jid in one page', async () => {
    const items = [1, 2, 3, 4, 5].map((id) => dm(id, 'u1@s.whatsapp.net'));
    const { sender, calls } = harness({ pages: [page(items)], monotonic: new FakeClock(0) });
    const r = await sender.pollOnce(null);
    assert.deepEqual(r, { ok: true, cursor: null, errors: [] });
    assert.equal(textsTo(calls), DM_PER_RECIPIENT_MAX);
    assert.deepEqual(acked(calls).sort(), [1, 2, 3, 4, 5]);
  });

  it('refuses the 6th reply/holding to one DM jid: no send, no ack, not pending', async () => {
    const items = [1, 2, 3, 4, 5].map((id) => dm(id, 'u1@s.whatsapp.net'));
    const { sender, calls } = harness({
      pages: [page([...items, dm(6, 'u1@s.whatsapp.net', 'holding')]), EMPTY],
      monotonic: new FakeClock(0),
    });
    const r = await sender.pollOnce(null);
    assert.deepEqual(r.ok && r.errors, [limitErr(6, 'recipient')]);
    assert.equal(textsTo(calls), DM_PER_RECIPIENT_MAX);
    assert.ok(!calls.some((c) => c.op === 'text' && c.text === 't6'));
    assert.ok(!acked(calls).includes(6));
    const before = calls.length;
    const again = await sender.pollOnce(null);
    assert.deepEqual(again, { ok: true, cursor: null, errors: [] });
    assert.deepEqual(ops(calls.slice(before)), ['outbox']);
  });

  it('refuses the DM after DM_GLOBAL_MAX across jids with global', async () => {
    const items = Array.from({ length: DM_GLOBAL_MAX }, (_, i) => dm(i + 1, `u${i % 10}@s.whatsapp.net`));
    const { sender, calls } = harness({
      pages: [page([...items, dm(99, 'new@s.whatsapp.net')])],
      monotonic: new FakeClock(0),
    });
    const r = await sender.pollOnce(null);
    assert.deepEqual(r.ok && r.errors, [limitErr(99, 'global')]);
    assert.equal(textsTo(calls), DM_GLOBAL_MAX);
    assert.ok(!calls.some((c) => c.op === 'text' && c.chat === 'new@s.whatsapp.net'));
    assert.ok(!acked(calls).includes(99));
  });

  it('refuses at DM_WINDOW_MS - 1 and sends at DM_WINDOW_MS after the first send', async () => {
    const clock = new FakeClock(0);
    const items = [1, 2, 3, 4, 5].map((id) => dm(id, 'u1@s.whatsapp.net'));
    const { sender, calls } = harness({
      pages: [page(items), page([dm(6, 'u1@s.whatsapp.net')]), page([dm(6, 'u1@s.whatsapp.net')]), page([dm(6, 'u1@s.whatsapp.net')])],
      monotonic: clock,
    });
    await sender.pollOnce(null);
    let r = await sender.pollOnce(null);
    assert.deepEqual(r.ok && r.errors, [limitErr(6, 'recipient')]);
    await clock.advance(DM_WINDOW_MS - 1);
    r = await sender.pollOnce(null);
    assert.deepEqual(r.ok && r.errors, [limitErr(6, 'recipient')]);
    await clock.advance(1);
    const before = calls.length;
    r = await sender.pollOnce(null);
    assert.deepEqual(r, { ok: true, cursor: null, errors: [] });
    assert.deepEqual(ops(calls.slice(before)), ['outbox', 'text', 'ack:6']);
  });

  it('never limits group replies or react/file items to a DM jid', async () => {
    const groups = Array.from({ length: DM_GLOBAL_MAX + 5 }, (_, i) => dm(i + 1, 'g@g.us'));
    const others: Item[] = Array.from({ length: DM_PER_RECIPIENT_MAX + 2 }, (_, i) => [
      { id: 100 + 2 * i, chat_jid: 'u1@s.whatsapp.net', kind: 'react', reply_to: `M${i}`, emoji: 'ok' } as Item,
      { id: 101 + 2 * i, chat_jid: 'u1@s.whatsapp.net', kind: 'file', reply_to: null, doc_ref: `d${i}` } as Item,
    ]).flat();
    const { sender, calls } = harness({ pages: [page([...groups, ...others])], monotonic: new FakeClock(0) });
    const r = await sender.pollOnce(null);
    assert.deepEqual(r, { ok: true, cursor: null, errors: [] });
    assert.equal(acked(calls).length, groups.length + others.length);
    assert.equal(calls.filter((c) => c.op !== 'outbox' && c.op !== 'ack').length, groups.length + others.length);
  });

  it('shares one window across case and :device forms of a jid, and GOWA gets the original jid (#966)', async () => {
    const forms = ['user:5@s.whatsapp.net', 'USER@s.whatsapp.net', 'user@s.whatsapp.net'];
    const items = [1, 2, 3, 4, 5].map((id) => dm(id, forms[id % 3], id % 2 ? 'reply' : 'holding'));
    const { sender, calls } = harness({
      pages: [page([...items, dm(6, 'USER:9@S.WHATSAPP.NET')])],
      monotonic: new FakeClock(0),
    });
    const r = await sender.pollOnce(null);
    assert.deepEqual(r.ok && r.errors, [limitErr(6, 'recipient')]);
    assert.equal(textsTo(calls), DM_PER_RECIPIENT_MAX);
    assert.deepEqual(acked(calls).sort(), [1, 2, 3, 4, 5]);
    assert.ok(!calls.some((c) => c.op === 'text' && c.text === 't6'));
    const chats = calls.flatMap((c) => (c.op === 'text' ? [c.chat] : []));
    assert.deepEqual([...new Set(chats)].sort(), [...forms].sort());
  });

  it('refuses the 6th reply to one @lid jid with recipient (#966)', async () => {
    const items = [1, 2, 3, 4, 5].map((id) => dm(id, id % 2 ? '123@lid' : '123:7@LID'));
    const { sender, calls } = harness({ pages: [page([...items, dm(6, '123@lid')])], monotonic: new FakeClock(0) });
    const r = await sender.pollOnce(null);
    assert.deepEqual(r.ok && r.errors, [limitErr(6, 'recipient')]);
    assert.equal(textsTo(calls), DM_PER_RECIPIENT_MAX);
    assert.deepEqual(acked(calls).sort(), [1, 2, 3, 4, 5]);
    assert.ok(!acked(calls).includes(6));
  });

  it('counts @lid sends towards the global cap (#966)', async () => {
    const items = Array.from({ length: DM_GLOBAL_MAX }, (_, i) =>
      dm(i + 1, i % 2 ? `${i % 10}@lid` : `u${i % 10}@s.whatsapp.net`),
    );
    const { sender, calls } = harness({ pages: [page([...items, dm(99, '999@lid')])], monotonic: new FakeClock(0) });
    const r = await sender.pollOnce(null);
    assert.deepEqual(r.ok && r.errors, [limitErr(99, 'global')]);
    assert.equal(textsTo(calls), DM_GLOBAL_MAX);
    assert.ok(!calls.some((c) => c.op === 'text' && c.chat === '999@lid'));
    assert.ok(!acked(calls).includes(99));
  });

  it('never limits replies to an upper-case group jid (#966)', async () => {
    const groups = Array.from({ length: DM_GLOBAL_MAX + 5 }, (_, i) => dm(i + 1, 'G@G.US'));
    const { sender, calls } = harness({ pages: [page(groups)], monotonic: new FakeClock(0) });
    const r = await sender.pollOnce(null);
    assert.deepEqual(r, { ok: true, cursor: null, errors: [] });
    assert.equal(textsTo(calls), groups.length);
    assert.equal(acked(calls).length, groups.length);
  });

  it('sends and acks a refused item when core serves it again after the window', async () => {
    const clock = new FakeClock(0);
    const items = [1, 2, 3, 4, 5].map((id) => dm(id, 'u1@s.whatsapp.net'));
    const { sender, calls } = harness({
      pages: [page([...items, dm(6, 'u1@s.whatsapp.net')]), page([dm(6, 'u1@s.whatsapp.net')])],
      monotonic: clock,
    });
    let r = await sender.pollOnce(null);
    assert.deepEqual(r.ok && r.errors, [limitErr(6, 'recipient')]);
    await clock.advance(DM_WINDOW_MS);
    const before = calls.length;
    r = await sender.pollOnce(null);
    assert.deepEqual(r, { ok: true, cursor: null, errors: [] });
    assert.deepEqual(ops(calls.slice(before)), ['outbox', 'text', 'ack:6']);
  });

  it('counts a send that GOWA fails, and re-acks a pending item without checking the limit', async () => {
    let failFirst = true;
    let ackFails = 2;
    const { sender, calls } = harness({
      pages: [
        page([dm(1, 'u1@s.whatsapp.net')]),
        page([2, 3, 4, 5].map((id) => dm(id, 'u1@s.whatsapp.net'))),
        page([dm(5, 'u1@s.whatsapp.net'), dm(6, 'u1@s.whatsapp.net')]),
      ],
      send: () => {
        if (failFirst) {
          failFirst = false;
          return { ok: false, message: 'gowa down' };
        }
        return { ok: true, gowa_msg_id: 'G' };
      },
      ack: (id) => (id === 5 && ackFails-- > 0 ? coreErr('INTERNAL', 9001) : ok(null)),
      monotonic: new FakeClock(0),
    });
    let r = await sender.pollOnce(null);
    assert.deepEqual(r.ok && r.errors.map((e) => e.source), ['gowa']);
    r = await sender.pollOnce(null);
    assert.deepEqual(r.ok && r.errors.map((e) => [e.source, e.outbox_id]), [['core', 5]]);
    const before = calls.length;
    r = await sender.pollOnce(null);
    assert.deepEqual(r.ok && r.errors.map((e) => [e.code, e.source, e.outbox_id]), [
      ['INTERNAL', 'core', 5],
      ['BUSY', 'limit', 6],
    ]);
    assert.deepEqual(ops(calls.slice(before)), ['ack:5', 'outbox', 'ack:5']);
  });
});
