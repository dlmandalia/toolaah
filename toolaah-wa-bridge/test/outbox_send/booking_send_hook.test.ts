import assert from 'node:assert/strict';
import { describe, it } from 'node:test';

import { createOutboxSender } from '../../src/outbox_send/index.ts';
import type {
  BookingPort,
  CoreResult,
  GowaResult,
  OutboxError,
  WaAck,
  WaOutboxItem,
  WaOutboxPage,
} from '../../src/outbox_send/index.ts';
import {
  ACK_RETRY_MS,
  createBookingPort,
  loadSendLog,
  replayBookingSends,
  sendBookingPost,
} from '../../src/outbox_send/booking_send_hook.ts';
import type {
  BookingCore,
  BookingEnv,
  BookingGowa,
  BookingRef,
  BookingSendMsg,
  FailBody,
  Result,
  SendLog,
  SendLogError,
  UnknownBody,
} from '../../src/outbox_send/booking_send_hook.ts';

const NOW = '2026-12-03T10:15:02Z';
const STAMPS = { t0: '2026-12-03T10:15:00Z', t1: '2026-12-03T10:15:00.120Z' };
const NEVER = { aborted: false };

type OpenEntry = { idem_key: string; att: number; phase: 'ATTEMPTING' | 'ACCEPTED'; wa_msg_id?: string };

type Call =
  | { op: 'attempting'; idem_key: string; att: number; caller_id?: string }
  | { op: 'accepted'; idem_key: string; att: number; wa_msg_id: string }
  | { op: 'confirmed'; idem_key: string; att: number }
  | { op: 'replayOpen' }
  | { op: 'send'; payload: unknown }
  | { op: 'ack'; ref: BookingRef; body: WaAck; ok: boolean }
  | { op: 'fail'; ref: BookingRef; body: FailBody }
  | { op: 'unknown'; ref: BookingRef; body: UnknownBody }
  | { op: 'wait'; ms: number }
  | { op: 'outbox' }
  | { op: 'coreAck'; id: number; body: WaAck }
  | { op: 'text'; chat: string; text: string; quote: string | null }
  | { op: 'react'; chat: string; msgId: string; emoji: string }
  | { op: 'file'; chat: string; docRef: string };

type LogReply = Result<void, SendLogError> | 'throw';

const LOG_OK: Result<void, SendLogError> = { ok: true, value: undefined };
const ok = <T>(value: T): CoreResult<T> => ({ ok: true, value });
const coreErr = (code: string, num: number): CoreResult<never> => ({ ok: false, error: { code, num } });
const page = (items: WaOutboxItem[], next_cursor: string | null = null): CoreResult<WaOutboxPage> => ok({ items, next_cursor });

/** Fake log, GOWA, core and env that all write to one ordered call log. */
function fakes(o: {
  attempting?: LogReply;
  accepted?: LogReply;
  open?: OpenEntry[] | 'throw';
  gowa?: GowaResult | 'throw';
  /** Replies to successive acks; once used up, acks succeed. */
  acks?: Array<CoreResult<unknown> | 'throw'>;
  fail?: CoreResult<unknown>;
  unknown?: CoreResult<unknown>;
  /** Aborts the signal on the n-th wait. */
  abortOnWait?: number;
} = {}) {
  const calls: Call[] = [];
  const reply = (r: LogReply | undefined) => {
    if (r === 'throw') throw new Error('log boom');
    return r ?? LOG_OK;
  };
  const log: SendLog = {
    attempting: async ({ idem_key, att, caller_id }) => {
      calls.push({ op: 'attempting', idem_key, att, ...(caller_id === undefined ? {} : { caller_id }) });
      return reply(o.attempting);
    },
    accepted: async ({ idem_key, att, wa_msg_id }) => {
      calls.push({ op: 'accepted', idem_key, att, wa_msg_id });
      return reply(o.accepted);
    },
    confirmed: async ({ idem_key, att }) => {
      calls.push({ op: 'confirmed', idem_key, att });
      return LOG_OK;
    },
    replayOpen: async () => {
      calls.push({ op: 'replayOpen' });
      if (o.open === 'throw') throw new Error('replay boom');
      return o.open ?? [];
    },
  };
  const gowa: BookingGowa = {
    send: async (payload) => {
      calls.push({ op: 'send', payload });
      if (o.gowa === 'throw') throw new Error('gowa boom');
      return o.gowa ?? { ok: true, gowa_msg_id: 'WA-1' };
    },
  };
  const acks = [...(o.acks ?? [])];
  const core: BookingCore = {
    ack: async (ref, body) => {
      const r = acks.shift() ?? ok(null);
      calls.push({ op: 'ack', ref, body, ok: r !== 'throw' && r.ok });
      if (r === 'throw') throw new Error('ack boom');
      return r;
    },
    fail: async (ref, body) => {
      calls.push({ op: 'fail', ref, body });
      return o.fail ?? ok(null);
    },
    unknown: async (ref, body) => {
      calls.push({ op: 'unknown', ref, body });
      return o.unknown ?? ok(null);
    },
  };
  const signal = { aborted: false };
  let waits = 0;
  const env: BookingEnv = {
    clock: { now: () => NOW },
    wait: async (ms) => {
      calls.push({ op: 'wait', ms });
      waits += 1;
      if (waits === o.abortOnWait) signal.aborted = true;
    },
    signal,
  };
  const count = (op: Call['op']) => calls.filter((c) => c.op === op).length;
  return { calls, log, gowa, core, env, signal, count };
}

const msg = (over: Partial<BookingSendMsg> = {}): BookingSendMsg => ({
  outbox_id: 7,
  idem_key: 'bk-7',
  att: 2,
  payload: { to: '9198@s.whatsapp.net', template: 'booking_ok' },
  lease_deadline_ms: Date.now() + 60_000,
  stamps: STAMPS,
  ...over,
});

const ops = (calls: Call[]): string[] =>
  calls.map((c) => (c.op === 'ack' ? `ack(${c.ok ? 'ok' : 'fail'})` : c.op));

const booking = (id: number, over: Partial<WaOutboxItem> = {}): WaOutboxItem => ({
  id,
  chat_jid: '9198@s.whatsapp.net',
  kind: 'booking_post',
  reply_to: null,
  idem_key: `bk-${id}`,
  attempt_no: 1,
  payload: { template: 'booking_ok', id },
  lease_remaining_ms: 10_000,
  ...over,
});

const GENERIC: WaOutboxItem[] = [
  { id: 1, chat_jid: 'a@s.whatsapp.net', kind: 'reply', reply_to: 'M1', text: 'hello' },
  { id: 2, chat_jid: 'b@s.whatsapp.net', kind: 'react', reply_to: 'M2', emoji: 'ok' },
  { id: 3, chat_jid: 'c@s.whatsapp.net', kind: 'file', reply_to: 'M3', doc_ref: 'doc-3' },
  { id: 4, chat_jid: 'd@s.whatsapp.net', kind: 'holding', reply_to: 'M4', text: 'one moment' },
];

/** A sender with fake core, GOWA and stamps; GOWA and core calls share `calls`. */
function sender(o: { pages: CoreResult<WaOutboxPage>[]; booking?: BookingPort; calls?: Call[]; onOutbox?: () => void }) {
  const calls = o.calls ?? [];
  let n = 0;
  const gowaSend = async (c: Call): Promise<GowaResult> => {
    calls.push(c);
    n += 1;
    return { ok: true, gowa_msg_id: `G${n}` };
  };
  const s = createOutboxSender({
    core: {
      outbox: async () => {
        calls.push({ op: 'outbox' });
        o.onOutbox?.();
        return o.pages.shift() ?? page([]);
      },
      ack: async (id, body) => {
        calls.push({ op: 'coreAck', id, body });
        return ok(null);
      },
    },
    gowa: {
      sendText: (chat, text, quote) => gowaSend({ op: 'text', chat, text, quote }),
      sendReact: (chat, msgId, emoji) => gowaSend({ op: 'react', chat, msgId, emoji }),
      sendFile: (chat, docRef) => gowaSend({ op: 'file', chat, docRef }),
    },
    clock: { now: () => NOW },
    monotonic: { monotonicMs: () => 0 },
    stamps: { lookup: async () => STAMPS },
    ...(o.booking ? { booking: o.booking } : {}),
  });
  return { sender: s, calls };
}

const generic = (calls: Call[]) => calls.filter((c) => ['text', 'react', 'file', 'coreAck'].includes(c.op));

describe('booking_send_hook', () => {
  it('booking_send_attempting_fsync_before_gowa', async () => {
    const f = fakes();
    const r = await sendBookingPost(f.log, f.core, f.gowa, msg({ caller_id: 'C-1' }), f.env);
    assert.equal(r, null);
    assert.deepEqual(ops(f.calls).slice(0, 2), ['attempting', 'send']);
    assert.deepEqual(f.calls[0], { op: 'attempting', idem_key: 'bk-7', att: 2, caller_id: 'C-1' });
  });

  it('booking_send_fsync_fail_does_not_call_gowa_reports_local_log', async () => {
    for (const error of ['FsyncFailed', 'Full', 'Corrupt'] as const) {
      const f = fakes({ attempting: { ok: false, error } });
      const r = await sendBookingPost(f.log, f.core, f.gowa, msg(), f.env);
      assert.equal(f.count('send'), 0, error);
      assert.deepEqual(ops(f.calls), ['attempting', 'fail'], error);
      const fail = f.calls[1] as Extract<Call, { op: 'fail' }>;
      assert.deepEqual(fail.body, { reason: error, class: 'local_log', definitive: true, attempt_no: 2 });
      assert.deepEqual(fail.ref, { idem_key: 'bk-7', attempt_no: 2, outbox_id: 7 });
      assert.equal(r?.code, 'INTERNAL');
      assert.equal(r?.num, 9001);
      assert.equal(r?.source, 'booking');
      assert.equal(r?.outbox_id, 7);
    }
    const thrown = fakes({ attempting: 'throw' });
    const r = await sendBookingPost(thrown.log, thrown.core, thrown.gowa, msg(), thrown.env);
    assert.equal(thrown.count('send'), 0);
    assert.equal(thrown.count('fail'), 1);
    assert.equal(r?.source, 'booking');
  });

  it('booking_send_accepted_then_ack_then_confirmed', async () => {
    const f = fakes();
    assert.equal(await sendBookingPost(f.log, f.core, f.gowa, msg(), f.env), null);
    assert.deepEqual(ops(f.calls), ['attempting', 'send', 'accepted', 'ack(ok)', 'confirmed']);
    assert.deepEqual(f.calls[2], { op: 'accepted', idem_key: 'bk-7', att: 2, wa_msg_id: 'WA-1' });
    const ack = f.calls[3] as Extract<Call, { op: 'ack' }>;
    assert.deepEqual(ack.body, { gowa_msg_id: 'WA-1', sent_at: NOW, t0: STAMPS.t0, t1: STAMPS.t1, t7: NOW });
    for (const v of Object.values(ack.body)) assert.equal(typeof v, 'string');

    const retry = fakes({ acks: [coreErr('UNAVAILABLE', 3001)] });
    assert.equal(await sendBookingPost(retry.log, retry.core, retry.gowa, msg({ stamps: null }), retry.env), null);
    assert.deepEqual(ops(retry.calls), ['attempting', 'send', 'accepted', 'ack(fail)', 'wait', 'ack(ok)', 'confirmed']);
    assert.deepEqual(retry.calls[4], { op: 'wait', ms: ACK_RETRY_MS });
    const body = (retry.calls[5] as Extract<Call, { op: 'ack' }>).body;
    assert.deepEqual(body, { gowa_msg_id: 'WA-1', sent_at: NOW, t0: NOW, t1: NOW, t7: NOW });
  });

  it('booking_send_past_local_deadline_no_gowa_reports_unknown', async () => {
    const f = fakes();
    const r = await sendBookingPost(f.log, f.core, f.gowa, msg({ lease_deadline_ms: Date.now() - 1 }), f.env);
    assert.deepEqual(ops(f.calls), ['unknown']);
    const u = f.calls[0] as Extract<Call, { op: 'unknown' }>;
    assert.equal(u.body.phase, 'ATTEMPTING');
    assert.equal(u.body.attempt_no, 2);
    assert.equal(r?.source, 'booking');
    assert.equal(r?.outbox_id, 7);
  });

  it('replay_attempting_posts_unknown_never_resends', async () => {
    const f = fakes({ open: [{ idem_key: 'bk-9', att: 3, phase: 'ATTEMPTING' }] });
    assert.deepEqual(await replayBookingSends(f.log, f.core, f.env), []);
    assert.deepEqual(ops(f.calls), ['replayOpen', 'unknown']);
    const u = f.calls[1] as Extract<Call, { op: 'unknown' }>;
    assert.deepEqual(u.ref, { idem_key: 'bk-9', attempt_no: 3 });
    assert.deepEqual(u.body.phase, 'ATTEMPTING');
    assert.equal(u.body.attempt_no, 3);
    assert.equal(f.count('send'), 0);
  });

  it('replay_accepted_reposts_ack', async () => {
    const f = fakes({
      open: [{ idem_key: 'bk-9', att: 1, phase: 'ACCEPTED', wa_msg_id: 'WA-9' }],
      acks: [coreErr('UNAVAILABLE', 3001), 'throw'],
    });
    assert.deepEqual(await replayBookingSends(f.log, f.core, f.env), []);
    assert.deepEqual(ops(f.calls), ['replayOpen', 'ack(fail)', 'wait', 'ack(fail)', 'wait', 'ack(ok)', 'confirmed']);
    const ack = f.calls[5] as Extract<Call, { op: 'ack' }>;
    assert.deepEqual(ack.ref, { idem_key: 'bk-9', attempt_no: 1 });
    assert.deepEqual(ack.body, { gowa_msg_id: 'WA-9', sent_at: NOW, t0: NOW, t1: NOW, t7: NOW });
    assert.deepEqual(f.calls[6], { op: 'confirmed', idem_key: 'bk-9', att: 1 });
    assert.equal(f.count('send'), 0);
  });

  it('generic_kind_send_unchanged', async () => {
    const without = sender({ pages: [page(GENERIC)] });
    const f = fakes();
    const port = createBookingPort({ log: f.log, core: f.core, gowa: f.gowa, clock: f.env.clock, wait: f.env.wait });
    const withPort = sender({ pages: [page(GENERIC)], booking: port });
    const a = await without.sender.pollOnce(null);
    const b = await withPort.sender.pollOnce(null);
    assert.deepEqual(a, { ok: true, cursor: null, errors: [] });
    assert.deepEqual(b, a);
    assert.equal(generic(without.calls).length, 8);
    assert.deepEqual(generic(withPort.calls), generic(without.calls));
    assert.equal(f.calls.length, 0);
  });

  it('loadSendLog_undefined_booking_row_does_not_call_gowa', async () => {
    assert.equal(await loadSendLog(), undefined);
    const f = fakes();
    const port = createBookingPort({ log: undefined, core: f.core, gowa: f.gowa, clock: f.env.clock, wait: f.env.wait });
    for (const s of [sender({ pages: [page([booking(5), GENERIC[0]])], booking: port }), sender({ pages: [page([booking(5), GENERIC[0]])] })]) {
      const r = await s.sender.pollOnce(null);
      assert.ok(r.ok);
      assert.equal(r.errors.length, 1);
      assert.deepEqual(
        { code: r.errors[0].code, num: r.errors[0].num, source: r.errors[0].source, outbox_id: r.errors[0].outbox_id },
        { code: 'INTERNAL', num: 9001, source: 'booking', outbox_id: 5 },
      );
      assert.deepEqual(
        s.calls.filter((c) => c.op !== 'outbox').map((c) => c.op),
        ['text', 'coreAck'],
      );
    }
    assert.equal(f.calls.length, 0);
    assert.deepEqual(await port.replay(NEVER), []);
  });

  it('booking_post row validation: valid row passes, missing idem_key and booking keys on reply fail the page', async () => {
    const valid = sender({ pages: [page([booking(5, { caller_id: 'C-1', claim_key: 'K-5' })])] });
    assert.ok((await valid.sender.pollOnce(null)).ok);

    const bad: WaOutboxItem[] = [
      { ...booking(5), idem_key: undefined } as WaOutboxItem,
      { ...booking(5), idem_key: '' },
      { ...booking(5), attempt_no: 0 },
      { ...booking(5), payload: undefined },
      { ...booking(5), lease_remaining_ms: Number.NaN },
      { ...booking(5), caller_id: 5 as unknown as string },
    ];
    delete (bad[0] as Partial<WaOutboxItem>).idem_key;
    delete (bad[3] as Partial<WaOutboxItem>).payload;
    for (const key of ['idem_key', 'attempt_no', 'payload', 'lease_remaining_ms', 'caller_id'] as const) {
      bad.push({ ...GENERIC[0], [key]: booking(5)[key] ?? 'C-1' } as WaOutboxItem);
    }
    for (const item of bad) {
      const r = await sender({ pages: [page([item])] }).sender.pollOnce(null);
      assert.ok(!r.ok, JSON.stringify(item));
      assert.deepEqual({ code: r.error.code, num: r.error.num, source: r.error.source }, { code: 'VALIDATION', num: 1001, source: 'page' });
    }
  });

  it('booking row goes to the port with the run signal, never to sendText/sendReact/sendFile', async () => {
    const seen: Array<{ msg: BookingSendMsg; aborted: boolean }> = [];
    const port: BookingPort = {
      send: async (m, signal) => {
        seen.push({ msg: m, aborted: signal.aborted });
        return null;
      },
      replay: async () => [],
    };
    const before = Date.now();
    const s = sender({ pages: [page([booking(5, { reply_to: 'M5', caller_id: 'C-1' })])], booking: port });
    const r = await s.sender.pollOnce(null);
    assert.deepEqual(r, { ok: true, cursor: null, errors: [] });
    assert.deepEqual(s.calls.map((c) => c.op), ['outbox']);
    assert.equal(seen.length, 1);
    const { lease_deadline_ms, ...rest } = seen[0].msg;
    assert.deepEqual(rest, {
      outbox_id: 5,
      idem_key: 'bk-5',
      att: 1,
      payload: { template: 'booking_ok', id: 5 },
      caller_id: 'C-1',
      stamps: STAMPS,
    });
    assert.ok(lease_deadline_ms >= before + 10_000 - 1000 && lease_deadline_ms <= Date.now() + 10_000 - 1000);
    assert.equal(seen[0].aborted, false);

    // No stamp key: stamps is null.
    const s2 = sender({ pages: [page([booking(6)])], booking: port });
    await s2.sender.pollOnce(null);
    assert.equal(seen[1].msg.stamps, null);

    // A port error comes back as the item's error and does not enter `pending`.
    const failing: BookingPort = { send: async () => ({ code: 'INTERNAL', num: 9001, source: 'gowa', outbox_id: 8 }), replay: async () => [] };
    const s3 = sender({ pages: [page([booking(8)]), page([])], booking: failing });
    assert.equal((await s3.sender.pollOnce(null)).ok && (await s3.sender.pollOnce(null)).ok, true);
    assert.deepEqual(s3.calls.map((c) => c.op), ['outbox', 'outbox']);
  });

  it('mixed page with no booking port still sends and acks the reply', async () => {
    const s = sender({ pages: [page([GENERIC[0], booking(5)])] });
    const r = await s.sender.pollOnce(null);
    assert.ok(r.ok);
    assert.deepEqual(r.errors.map((e) => [e.code, e.num, e.source, e.outbox_id]), [['INTERNAL', 9001, 'booking', 5]]);
    assert.deepEqual(s.calls.map((c) => c.op), ['outbox', 'text', 'coreAck']);
  });

  it('run replays booking sends once before the first poll and reports their errors', async () => {
    const calls: Call[] = [];
    const signal = { aborted: false };
    let replays = 0;
    const port: BookingPort = {
      send: async () => null,
      replay: async (sig) => {
        replays += 1;
        calls.push({ op: 'replayOpen' });
        assert.equal(sig, signal);
        return [{ code: 'INTERNAL', num: 9001, source: 'core', message: 'replay unknown failed' }];
      },
    };
    let polls = 0;
    const s = sender({
      pages: [page([]), page([])],
      booking: port,
      calls,
      onOutbox: () => {
        polls += 1;
        if (polls === 2) signal.aborted = true;
      },
    });
    const reported: OutboxError[][] = [];
    const r = await s.sender.run({
      signal,
      onErrors: (e) => {
        reported.push(e);
        throw new Error('faulty reporter');
      },
    });
    assert.equal(r.error, undefined);
    assert.equal(replays, 1);
    assert.deepEqual(calls.map((c) => c.op), ['replayOpen', 'outbox', 'outbox']);
    assert.equal(reported.length, 1);
    assert.equal(reported[0][0].message, 'replay unknown failed');
  });

  it('a /fail answered with 2018 falls back to /unknown', async () => {
    const f = fakes({ attempting: { ok: false, error: 'Full' }, fail: coreErr('VALIDATION', 2018) });
    const r = await sendBookingPost(f.log, f.core, f.gowa, msg(), f.env);
    assert.deepEqual(ops(f.calls), ['attempting', 'fail', 'unknown']);
    const u = f.calls[2] as Extract<Call, { op: 'unknown' }>;
    assert.deepEqual(u.body.phase, 'ATTEMPTING');
    assert.equal(u.body.attempt_no, 2);
    assert.equal(f.count('send'), 0);
    assert.equal(r?.source, 'booking');
  });

  it('a GOWA error reports /unknown, never /fail, and never resends', async () => {
    for (const gowa of [{ ok: false, message: '400 bad number' } as const, 'throw' as const]) {
      const f = fakes({ gowa });
      const r = await sendBookingPost(f.log, f.core, f.gowa, msg(), f.env);
      assert.deepEqual(ops(f.calls), ['attempting', 'send', 'unknown']);
      assert.equal(r?.source, 'gowa');
      assert.equal(r?.outbox_id, 7);
    }
  });

  it('ack retry stops on abort without confirmed', async () => {
    const down = coreErr('UNAVAILABLE', 3001);
    const f = fakes({ acks: [down, down, down, down], abortOnWait: 2 });
    const r = await sendBookingPost(f.log, f.core, f.gowa, msg(), f.env);
    assert.deepEqual(ops(f.calls), ['attempting', 'send', 'accepted', 'ack(fail)', 'wait', 'ack(fail)', 'wait']);
    assert.equal(f.count('confirmed'), 0);
    assert.equal(r?.source, 'core');
    assert.equal(r?.outbox_id, 7);

    // accepted failing still acks, and the error names it.
    const g = fakes({ accepted: { ok: false, error: 'FsyncFailed' } });
    const r2 = await sendBookingPost(g.log, g.core, g.gowa, msg(), g.env);
    assert.deepEqual(ops(g.calls), ['attempting', 'send', 'accepted', 'ack(ok)', 'confirmed']);
    assert.equal(r2?.source, 'booking');
    assert.match(r2?.message ?? '', /accepted/);
  });

  it('a duplicate idem_key:att makes no second GOWA call', async () => {
    const f = fakes();
    const port = createBookingPort({ log: f.log, core: f.core, gowa: f.gowa, clock: f.env.clock, wait: f.env.wait });
    assert.equal(await port.send(msg(), NEVER), null);
    const before = f.calls.length;
    const r = await port.send(msg({ outbox_id: 8 }), NEVER);
    assert.equal(f.calls.length, before);
    assert.equal(f.count('send'), 1);
    assert.equal(r?.source, 'booking');
    assert.equal(r?.outbox_id, 8);
    // A new attempt number is a new pair.
    assert.equal(await port.send(msg({ att: 3 }), NEVER), null);
    assert.equal(f.count('send'), 2);
  });

  it('replay: one failure does not stop the rest, replayOpen throwing is one error, query_escalate keys are skipped', async () => {
    const f = fakes({
      open: [
        { idem_key: 'bk-1', att: 1, phase: 'ACCEPTED' },
        { idem_key: 'query_escalate:4', att: 1, phase: 'ATTEMPTING' },
        { idem_key: 'bk-2', att: 1, phase: 'ATTEMPTING' },
      ],
      unknown: coreErr('UNAVAILABLE', 3001),
    });
    const errors = await replayBookingSends(f.log, f.core, f.env);
    assert.deepEqual(ops(f.calls), ['replayOpen', 'unknown']);
    assert.equal(errors.length, 2);
    assert.deepEqual(errors.map((e) => e.source), ['booking', 'core']);
    for (const e of errors) assert.equal(e.outbox_id, undefined);

    const t = fakes({ open: 'throw' });
    const te = await replayBookingSends(t.log, t.core, t.env);
    assert.equal(te.length, 1);
    assert.equal(te[0].source, 'booking');
  });
});
