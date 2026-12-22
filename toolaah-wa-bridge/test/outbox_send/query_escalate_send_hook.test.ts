import assert from 'node:assert/strict';
import { describe, it } from 'node:test';

import { createOutboxSender } from '../../src/outbox_send/index.ts';
import type { CoreResult, GowaResult, OutboxError, WaAck, WaOutboxItem, WaOutboxPage } from '../../src/outbox_send/index.ts';
import { loadSendLog, toQueryEscalateMsg } from '../../src/outbox_send/query_escalate_send_hook.ts';
import type {
  FailBody,
  SendLog,
  SendLogError,
  SendLogOpenKey,
  SendLogResult,
  UnknownBody,
} from '../../src/outbox_send/query_escalate_send_hook.ts';

const NOW = '2026-12-03T10:15:02Z';
const STAMPS = { t0: '2026-12-03T10:15:00Z', t1: '2026-12-03T10:15:00.120Z' };

type Call =
  | { op: 'outbox' }
  | { op: 'ack'; id: number; body: WaAck; key: string }
  | { op: 'unknown'; id: number; body: UnknownBody; key: string }
  | { op: 'fail'; id: number; body: FailBody; key: string }
  | { op: 'text'; chat: string; text: string; quote: string | null }
  | { op: 'react'; chat: string; msgId: string; emoji: string }
  | { op: 'file'; chat: string; docRef: string }
  | { op: 'attempting'; idem_key: string; att: number }
  | { op: 'accepted'; idem_key: string; att: number; wa_msg_id: string }
  | { op: 'confirmed'; idem_key: string; att: number }
  | { op: 'replayOpen' };

type LogReply = SendLogResult<void, SendLogError> | (() => SendLogResult<void, SendLogError>);
type CoreReply = (id: number) => CoreResult<null>;

const ok = <T>(value: T): CoreResult<T> => ({ ok: true, value });
const coreErr = (code: string, num: number): CoreResult<never> => ({ ok: false, error: { code, num } });
const page = (items: WaOutboxItem[], next_cursor: string | null = null): CoreResult<WaOutboxPage> => ok({ items, next_cursor });
const EMPTY = page([]);
const LOG_OK: SendLogResult<void, SendLogError> = { ok: true, value: undefined };

const qe = (id: number, over: Partial<WaOutboxItem> = {}): WaOutboxItem => ({
  id,
  chat_jid: 'admin@s.whatsapp.net',
  kind: 'query_escalate',
  reply_to: null,
  text: `Q-${id} needs you`,
  attempt_no: 1,
  lease_remaining_ms: 30000,
  ...over,
});

/** A fake SendLog, core and GOWA that all write to one ordered call log. */
function harness(o: {
  pages: CoreResult<WaOutboxPage>[];
  withHook?: boolean;
  log?: 'missing' | 'loaderThrows';
  open?: SendLogOpenKey[];
  attempting?: LogReply;
  accepted?: LogReply;
  ack?: CoreReply;
  unknown?: CoreReply;
  fail?: CoreReply;
  send?: (c: Call) => GowaResult;
  onOutbox?: (n: number) => void;
}) {
  const calls: Call[] = [];
  let polls = 0;
  let sends = 0;
  let loads = 0;
  const logReply = (r: LogReply | undefined) => (typeof r === 'function' ? r() : (r ?? LOG_OK));
  const log: SendLog = {
    attempting: async ({ idem_key, att }) => {
      calls.push({ op: 'attempting', idem_key, att });
      return logReply(o.attempting);
    },
    accepted: async ({ idem_key, att, wa_msg_id }) => {
      calls.push({ op: 'accepted', idem_key, att, wa_msg_id });
      return logReply(o.accepted);
    },
    confirmed: async ({ idem_key, att }) => {
      calls.push({ op: 'confirmed', idem_key, att });
      return LOG_OK;
    },
    replayOpen: async () => {
      calls.push({ op: 'replayOpen' });
      return o.open ?? [];
    },
  };
  const send = async (c: Call): Promise<GowaResult> => {
    calls.push(c);
    sends += 1;
    return o.send ? o.send(c) : { ok: true, gowa_msg_id: `G${sends}` };
  };
  const sender = createOutboxSender({
    core: {
      outbox: async () => {
        calls.push({ op: 'outbox' });
        polls += 1;
        o.onOutbox?.(polls);
        return o.pages.shift() ?? EMPTY;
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
    monotonic: { monotonicMs: () => 0 },
    stamps: { lookup: async () => STAMPS },
    ...(o.withHook === false
      ? {}
      : {
          queryEscalate: {
            core: {
              unknown: async (id, body, key) => {
                calls.push({ op: 'unknown', id, body, key });
                return o.unknown ? o.unknown(id) : ok(null);
              },
              fail: async (id, body, key) => {
                calls.push({ op: 'fail', id, body, key });
                return o.fail ? o.fail(id) : ok(null);
              },
            },
            loadSendLog: async () => {
              loads += 1;
              if (o.log === 'loaderThrows') throw new Error('loader boom');
              return o.log === 'missing' ? undefined : log;
            },
          },
        }),
  });
  return { sender, calls, loads: () => loads };
}

const ops = (calls: Call[]): string[] =>
  calls.map((c) => ('id' in c ? `${c.op}:${c.id}` : c.op));
const gowaCalls = (calls: Call[]) => calls.filter((c) => c.op === 'text' || c.op === 'react' || c.op === 'file');
const brief = (e: OutboxError) => [e.code, e.num, e.source, e.outbox_id];
const KEY = (id: number) => `query_escalate:${id}`;

describe('query_escalate_send_hook', () => {
  it('attempting_fsync_before_gowa', async () => {
    let attemptingDone = false;
    let doneBeforeSend: boolean | undefined;
    const { sender, calls } = harness({
      pages: [page([qe(5, { attempt_no: 2 })])],
      attempting: () => {
        attemptingDone = true;
        return LOG_OK;
      },
      send: () => {
        doneBeforeSend = attemptingDone;
        return { ok: true, gowa_msg_id: 'WA5' };
      },
    });
    const r = await sender.pollOnce(null);
    assert.deepEqual(r, { ok: true, cursor: null, errors: [] });
    assert.equal(doneBeforeSend, true);
    assert.deepEqual(ops(calls), ['outbox', 'attempting', 'text', 'accepted', 'ack:5', 'confirmed']);
    assert.deepEqual(calls.slice(1), [
      { op: 'attempting', idem_key: KEY(5), att: 2 },
      { op: 'text', chat: 'admin@s.whatsapp.net', text: 'Q-5 needs you', quote: null },
      { op: 'accepted', idem_key: KEY(5), att: 2, wa_msg_id: 'WA5' },
      { op: 'ack', id: 5, body: { gowa_msg_id: 'WA5', sent_at: NOW, t0: NOW, t1: NOW, t7: NOW }, key: '5' },
      { op: 'confirmed', idem_key: KEY(5), att: 2 },
    ]);
  });

  it('kill_after_attempting_restart_reports_unknown_no_gowa', async () => {
    const ac = new AbortController();
    const { sender, calls } = harness({
      pages: [page([qe(11, { attempt_no: 3 })])],
      open: [{ idem_key: KEY(11), att: 3, phase: 'ATTEMPTING' }],
      onOutbox: () => ac.abort(),
    });
    const done = await sender.run({ signal: ac.signal });
    assert.deepEqual(done, { cursor: null });
    const unknowns = calls.filter((c) => c.op === 'unknown');
    assert.deepEqual(unknowns, [
      { op: 'unknown', id: 11, body: { reason: 'restart_attempting', phase: 'ATTEMPTING', attempt_no: 3 }, key: '11' },
    ]);
    assert.equal(gowaCalls(calls).length, 0);
    assert.equal(calls.filter((c) => c.op === 'ack').length, 0);
    assert.equal(calls.filter((c) => c.op === 'attempting').length, 0);
    assert.deepEqual(ops(calls), ['replayOpen', 'unknown:11', 'confirmed', 'outbox']);
  });

  it('kill_after_accepted_restart_reposts_ack_only', async () => {
    const ac = new AbortController();
    const { sender, calls } = harness({
      pages: [page([qe(12)])],
      open: [{ idem_key: KEY(12), att: 1, phase: 'ACCEPTED', wa_msg_id: 'WA-logged' }],
      onOutbox: () => ac.abort(),
    });
    await sender.run({ signal: ac.signal });
    assert.deepEqual(
      calls.filter((c) => c.op === 'ack'),
      [{ op: 'ack', id: 12, body: { gowa_msg_id: 'WA-logged', sent_at: NOW, t0: NOW, t1: NOW, t7: NOW }, key: '12' }],
    );
    assert.equal(gowaCalls(calls).length, 0);
    assert.equal(calls.filter((c) => c.op === 'unknown' || c.op === 'fail').length, 0);
    assert.deepEqual(ops(calls), ['replayOpen', 'ack:12', 'confirmed', 'outbox']);
    assert.deepEqual(calls[2], { op: 'confirmed', idem_key: KEY(12), att: 1 });
  });

  it('send_log_missing_fails_closed', async () => {
    for (const mode of ['missing', 'loaderThrows'] as const) {
      const { sender, calls } = harness({
        pages: [page([qe(1), { id: 2, chat_jid: 'a@g.us', kind: 'reply', reply_to: 'R', text: 'hi' }])],
        log: mode,
      });
      const r = await sender.pollOnce(null);
      assert.ok(r.ok);
      assert.deepEqual(r.errors.map(brief), [['INTERNAL', 9001, 'gowa', 1]]);
      assert.match(r.errors[0]?.message ?? '', /send_log not loaded/);
      assert.deepEqual(gowaCalls(calls), [{ op: 'text', chat: 'a@g.us', text: 'hi', quote: 'R' }]);
      assert.deepEqual(ops(calls), ['outbox', 'text', 'ack:2']);
    }

    const noDeps = harness({ pages: [page([qe(1)])], withHook: false });
    const r = await noDeps.sender.pollOnce(null);
    assert.ok(r.ok);
    assert.deepEqual(r.errors.map(brief), [['INTERNAL', 9001, 'gowa', 1]]);
    assert.match(r.errors[0]?.message ?? '', /send_log not loaded/);
    assert.deepEqual(ops(noDeps.calls), ['outbox']);
  });

  it('attempting_fails_reports_local_log_no_gowa', async () => {
    for (const attempting of [{ ok: false, error: 'FsyncFailed' } as const, () => { throw new Error('disk'); }]) {
      const { sender, calls } = harness({ pages: [page([qe(3, { attempt_no: 2 }), qe(3, { attempt_no: 2 })])], attempting });
      const r = await sender.pollOnce(null);
      assert.ok(r.ok);
      assert.equal(gowaCalls(calls).length, 0);
      const fails = calls.filter((c) => c.op === 'fail');
      assert.equal(fails.length, 1);
      assert.deepEqual(fails[0] && [fails[0].id, fails[0].body.class, fails[0].body.definitive, fails[0].body.attempt_no, fails[0].key], [3, 'local_log', true, 2, '3']);
      assert.ok(r.errors.some((e) => e.outbox_id === 3 && /attempting/.test(e.message ?? '')));
      assert.equal(calls.filter((c) => c.op === 'unknown' || c.op === 'ack').length, 0);
    }
  });

  it('attempting_fails_fail_body_carries_the_error', async () => {
    const { sender, calls } = harness({ pages: [page([qe(3)])], attempting: { ok: false, error: 'FsyncFailed' } });
    await sender.pollOnce(null);
    assert.deepEqual(ops(calls), ['outbox', 'attempting', 'fail:3']);
    const fail = calls[2] as Extract<Call, { op: 'fail' }>;
    assert.deepEqual(fail.body, { reason: 'FsyncFailed', class: 'local_log', definitive: true, attempt_no: 1 });
  });

  it('gowa_error_reports_unknown_no_resend', async () => {
    for (const send of [() => ({ ok: false, message: 'gowa 500' }) as GowaResult, () => { throw new Error('timeout'); }]) {
      const { sender, calls } = harness({ pages: [page([qe(4)]), page([qe(4)]), page([qe(4)])], send });
      let r = await sender.pollOnce(null);
      assert.ok(r.ok);
      assert.deepEqual(r.errors.map(brief), [['INTERNAL', 9001, 'gowa', 4]]);
      r = await sender.pollOnce(null);
      assert.deepEqual(r, { ok: true, cursor: null, errors: [] });
      r = await sender.pollOnce(null);
      assert.deepEqual(r, { ok: true, cursor: null, errors: [] });
      assert.equal(gowaCalls(calls).length, 1);
      assert.deepEqual(ops(calls), ['outbox', 'attempting', 'text', 'unknown:4', 'confirmed', 'outbox', 'outbox']);
      const unknown = calls[3] as Extract<Call, { op: 'unknown' }>;
      assert.deepEqual([unknown.body, unknown.key], [{ reason: 'gowa_error', phase: 'ATTEMPTING', attempt_no: 1 }, '4']);
    }
  });

  it('a new attempt_no for the same id is a new send', async () => {
    const { sender, calls } = harness({ pages: [page([qe(4)]), page([qe(4, { attempt_no: 2 })])] });
    await sender.pollOnce(null);
    await sender.pollOnce(null);
    assert.equal(gowaCalls(calls).length, 2);
    assert.deepEqual(
      calls.filter((c) => c.op === 'attempting'),
      [
        { op: 'attempting', idem_key: KEY(4), att: 1 },
        { op: 'attempting', idem_key: KEY(4), att: 2 },
      ],
    );
  });

  it('fail_2018_reports_unknown', async () => {
    const { sender, calls } = harness({
      pages: [page([qe(6, { attempt_no: 4 })])],
      attempting: { ok: false, error: 'FsyncFailed' },
      fail: () => coreErr('VALIDATION', 2018),
    });
    const r = await sender.pollOnce(null);
    assert.ok(r.ok);
    assert.deepEqual(ops(calls), ['outbox', 'attempting', 'fail:6', 'unknown:6']);
    const unknown = calls[3] as Extract<Call, { op: 'unknown' }>;
    assert.deepEqual([unknown.body, unknown.key], [{ reason: 'fail_rejected', phase: 'ATTEMPTING', attempt_no: 4 }, '6']);
    assert.equal(gowaCalls(calls).length, 0);
    assert.deepEqual(await sender.pollOnce(null), { ok: true, cursor: null, errors: [] });
    assert.equal(calls.filter((c) => c.op === 'fail' || c.op === 'unknown').length, 2);
  });

  it('lease_expired_reports_unknown_no_gowa', async () => {
    for (const lease of [0, -5]) {
      const { sender, calls } = harness({ pages: [page([qe(7, { lease_remaining_ms: lease, attempt_no: 2 })])] });
      const r = await sender.pollOnce(null);
      assert.deepEqual(r, { ok: true, cursor: null, errors: [] });
      assert.deepEqual(ops(calls), ['outbox', 'unknown:7']);
      const unknown = calls[1] as Extract<Call, { op: 'unknown' }>;
      assert.deepEqual([unknown.body, unknown.key], [{ reason: 'lease_expired', phase: 'ATTEMPTING', attempt_no: 2 }, '7']);
    }
  });

  it('ack_failure_retried_next_poll_without_resend', async () => {
    const replies = [coreErr('BUSY', 3004)] as CoreResult<null>[];
    const { sender, calls } = harness({
      pages: [page([qe(8)]), page([qe(8)]), EMPTY],
      ack: () => replies.shift() ?? ok(null),
    });
    let r = await sender.pollOnce(null);
    assert.deepEqual(r.ok && r.errors.map(brief), [['BUSY', 3004, 'core', 8]]);
    // Retried at the poll start; the re-served row then makes no call at all.
    r = await sender.pollOnce(null);
    assert.deepEqual(r, { ok: true, cursor: null, errors: [] });
    r = await sender.pollOnce(null);
    assert.deepEqual(r, { ok: true, cursor: null, errors: [] });
    assert.deepEqual(ops(calls), [
      'outbox', 'attempting', 'text', 'accepted', 'ack:8',
      'ack:8', 'confirmed', 'outbox',
      'outbox',
    ]);
    assert.equal(gowaCalls(calls).length, 1);
    const acks = calls.filter((c) => c.op === 'ack');
    for (const a of acks) assert.deepEqual([a.body, a.key], [acks[0]?.body, '8']);
  });

  it('a pending report is re-run when the row is re-served, never the send', async () => {
    const replies = [coreErr('BUSY', 3004), coreErr('BUSY', 3004)] as CoreResult<null>[];
    const { sender, calls } = harness({
      pages: [page([qe(8)]), page([qe(8)]), EMPTY],
      unknown: () => replies.shift() ?? ok(null),
      send: () => ({ ok: false, message: 'down' }),
    });
    await sender.pollOnce(null);
    const r = await sender.pollOnce(null);
    assert.ok(r.ok);
    assert.deepEqual(ops(calls), ['outbox', 'attempting', 'text', 'unknown:8', 'unknown:8', 'outbox', 'unknown:8', 'confirmed']);
    assert.equal(gowaCalls(calls).length, 1);
    assert.deepEqual(await sender.pollOnce(null), { ok: true, cursor: null, errors: [] });
  });

  it('accepted log failure still acks and returns a typed error', async () => {
    const { sender, calls } = harness({ pages: [page([qe(9)])], accepted: { ok: false, error: 'FsyncFailed' } });
    const r = await sender.pollOnce(null);
    assert.ok(r.ok);
    assert.deepEqual(r.errors.map(brief), [['INTERNAL', 9001, 'gowa', 9]]);
    assert.match(r.errors[0]?.message ?? '', /accepted.*FsyncFailed/);
    assert.deepEqual(ops(calls), ['outbox', 'attempting', 'text', 'accepted', 'ack:9', 'confirmed']);
  });

  it('an ack 404 closes the key', async () => {
    const { sender, calls } = harness({ pages: [page([qe(10)])], ack: () => coreErr('NOT_FOUND', 1003) });
    const r = await sender.pollOnce(null);
    assert.deepEqual(r.ok && r.errors.map(brief), [['NOT_FOUND', 1003, 'core', 10]]);
    assert.deepEqual(ops(calls), ['outbox', 'attempting', 'text', 'accepted', 'ack:10', 'confirmed']);
    assert.deepEqual(await sender.pollOnce(null), { ok: true, cursor: null, errors: [] });
  });

  it('replay_ignores_foreign_keys', async () => {
    const { sender, calls, loads } = harness({
      pages: [page([qe(21)])],
      open: [
        { idem_key: 'booking_post:7', att: 1, phase: 'ATTEMPTING' },
        { idem_key: 'booking_post:8', att: 1, phase: 'ACCEPTED', wa_msg_id: 'B8' },
        { idem_key: KEY(20), att: 1, phase: 'ATTEMPTING' },
      ],
    });
    assert.deepEqual((await sender.replay()).map(brief), []);
    assert.deepEqual(ops(calls), ['replayOpen', 'unknown:20', 'confirmed']);
    assert.deepEqual(calls[2], { op: 'confirmed', idem_key: KEY(20), att: 1 });
    // The send path reuses the one loaded log.
    await sender.pollOnce(null);
    assert.equal(loads(), 1);
    assert.equal(gowaCalls(calls).length, 1);
  });

  it('a replayed row re-served by core makes no GOWA call or log write', async () => {
    const replies = [coreErr('BUSY', 3004)] as CoreResult<null>[];
    const { sender, calls } = harness({
      pages: [page([qe(30, { attempt_no: 2 })]), EMPTY],
      open: [{ idem_key: KEY(30), att: 2, phase: 'ATTEMPTING' }],
      unknown: () => replies.shift() ?? ok(null),
    });
    const errors = await sender.replay();
    assert.deepEqual(errors.map(brief), [['BUSY', 3004, 'core', 30]]);
    const r = await sender.pollOnce(null);
    assert.deepEqual(r, { ok: true, cursor: null, errors: [] });
    assert.deepEqual(ops(calls), ['replayOpen', 'unknown:30', 'unknown:30', 'confirmed', 'outbox']);
  });

  it('run hands replay errors to onErrors and keeps polling', async () => {
    const ac = new AbortController();
    const got: OutboxError[][] = [];
    const { sender, calls } = harness({
      pages: [EMPTY],
      open: [{ idem_key: KEY(31), att: 1, phase: 'ACCEPTED', wa_msg_id: 'W' }],
      ack: () => coreErr('BUSY', 3004),
      onOutbox: () => ac.abort(),
    });
    assert.deepEqual(await sender.run({ signal: ac.signal, onErrors: (e) => got.push(e) }), { cursor: null });
    assert.deepEqual(got.map((g) => g.map(brief)), [[['BUSY', 3004, 'core', 31]], [['BUSY', 3004, 'core', 31]]]);
    assert.deepEqual(ops(calls), ['replayOpen', 'ack:31', 'ack:31', 'outbox']);
  });

  it('pollOnce alone does not replay, and replay with no log does nothing', async () => {
    const { sender, calls } = harness({ pages: [EMPTY], open: [{ idem_key: KEY(1), att: 1, phase: 'ATTEMPTING' }] });
    await sender.pollOnce(null);
    assert.deepEqual(ops(calls), ['outbox']);

    const missing = harness({ pages: [], log: 'missing' });
    assert.deepEqual(await missing.sender.replay(), []);
    assert.deepEqual(missing.calls, []);
    const none = harness({ pages: [], withHook: false });
    assert.deepEqual(await none.sender.replay(), []);
  });

  it('generic_kinds_unchanged', async () => {
    const items: WaOutboxItem[] = [
      { id: 1, chat_jid: 'a@g.us', kind: 'reply', reply_to: 'R1', text: 'one' },
      { id: 2, chat_jid: 'b@g.us', kind: 'react', reply_to: 'R2', emoji: 'E' },
      { id: 3, chat_jid: 'c@g.us', kind: 'file', reply_to: null, claim_key: 'k3', doc_ref: 'd3' },
      { id: 4, chat_jid: 'd@g.us', kind: 'holding', reply_to: 'R4', text: 'Q-004' },
    ];
    const busyOnce = () => {
      let n = 0;
      return (id: number) => (id === 3 && n++ === 0 ? coreErr('BUSY', 3004) : ok(null));
    };
    const runs = await Promise.all(
      [true, false].map(async (withHook) => {
        const h = harness({ pages: [page(items, 'c1'), page([items[2] as WaOutboxItem]), EMPTY], withHook, ack: busyOnce() });
        const results = [await h.sender.pollOnce(null), await h.sender.pollOnce('c1'), await h.sender.pollOnce('c1')];
        return { results, calls: h.calls };
      }),
    );
    assert.deepEqual(runs[0], runs[1]);
    assert.equal(runs[0]?.calls.filter((c) => c.op === 'unknown' || c.op === 'fail' || c.op === 'replayOpen').length, 0);
  });

  it('validation: a query_escalate row with a non-null reply_to fails the page', async () => {
    const good = { id: 1, chat_jid: 'a@g.us', kind: 'reply', reply_to: null, text: 'ok' };
    for (const [name, bad] of [
      ['non-null reply_to', { ...qe(2), reply_to: 'R' }],
      ['empty text', { ...qe(2), text: '' }],
      ['no text', { ...qe(2), text: undefined }],
      ['attempt_no 0', { ...qe(2), attempt_no: 0 }],
      ['attempt_no not an integer', { ...qe(2), attempt_no: 1.5 }],
      ['no attempt_no', { ...qe(2), attempt_no: undefined }],
      ['lease not an integer', { ...qe(2), lease_remaining_ms: 1.5 }],
      ['no lease', { ...qe(2), lease_remaining_ms: undefined }],
      ['attempt_no on a reply', { id: 2, chat_jid: 'a@g.us', kind: 'reply', reply_to: null, text: 'x', attempt_no: 1 }],
      ['lease on a holding', { id: 2, chat_jid: 'a@g.us', kind: 'holding', reply_to: 'R', text: 'x', lease_remaining_ms: 5 }],
    ] as const) {
      const p = { items: [good, JSON.parse(JSON.stringify(bad))], next_cursor: 'c9' } as unknown as WaOutboxPage;
      const { sender, calls } = harness({ pages: [ok(p)] });
      const r = await sender.pollOnce('c1');
      assert.equal(r.ok, false, name);
      assert.deepEqual(!r.ok && brief(r.error), ['VALIDATION', 1001, 'page', undefined], name);
      assert.deepEqual(ops(calls), ['outbox'], name);
    }
  });

  it('toQueryEscalateMsg maps a row to the hook message', () => {
    assert.deepEqual(toQueryEscalateMsg(qe(42, { attempt_no: 3, lease_remaining_ms: 900 })), {
      id: 42,
      idem_key: 'query_escalate:42',
      chat_jid: 'admin@s.whatsapp.net',
      text: 'Q-42 needs you',
      attempt_no: 3,
      lease_remaining_ms: 900,
    });
  });

  it('load_send_log_missing_module_returns_undefined', async () => {
    assert.equal(await loadSendLog('./does-not-exist.ts'), undefined);
    assert.equal(await loadSendLog(), undefined, 'src/send_log is not on this branch');
    const js = (src: string) => `data:text/javascript,${encodeURIComponent(src)}`;
    assert.equal(await loadSendLog(js('export const other = 1;')), undefined);
    assert.equal(await loadSendLog(js('export const openSendLog = 5;')), undefined);
    assert.equal(await loadSendLog(js('export function openSendLog() { throw new Error("x"); }')), undefined);
    assert.equal(await loadSendLog(js('export async function openSendLog() { throw new Error("x"); }')), undefined);
    assert.deepEqual(await loadSendLog(js('export async function openSendLog() { return { tag: "log" }; }')), { tag: 'log' });
  });
});
