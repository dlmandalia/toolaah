import assert from 'node:assert/strict';
import * as fsp from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { describe, it } from 'node:test';

import { FakeClock } from '../../src/clock.ts';
import { replayBookingSends, sendBookingPost } from '../../src/outbox_send/booking_send_hook.ts';
import type { BookingCore, BookingEnv, BookingGowa, BookingSendMsg } from '../../src/outbox_send/booking_send_hook.ts';
import { INDEX_CAP, ROTATE_BYTES, openSendLog } from '../../src/send_log/index.ts';
import type { SendLogFs } from '../../src/send_log/index.ts';

const START_MS = Date.UTC(2026, 11, 5, 10, 0, 0);
const AT = '2026-12-05T10:00:00.000Z';
const NEVER = { aborted: false };

type Ctx = { after(fn: () => Promise<void>): void };

async function tempDir(t: Ctx): Promise<string> {
  const dir = await fsp.mkdtemp(join(tmpdir(), 'send_log-'));
  t.after(() => fsp.rm(dir, { recursive: true, force: true }));
  return dir;
}

const logDir = (dir: string) => join(dir, 'send_log');
const logFile = (dir: string) => join(dir, 'send_log', 'booking.jsonl');
const tmpFile = (dir: string) => join(dir, 'send_log', 'booking.jsonl.tmp');

async function size(path: string): Promise<number> {
  return (await fsp.stat(path)).size;
}

async function exists(path: string): Promise<boolean> {
  try {
    await fsp.stat(path);
    return true;
  } catch {
    return false;
  }
}

async function lines(dir: string): Promise<Array<Record<string, unknown>>> {
  const raw = await fsp.readFile(logFile(dir), 'utf8');
  return raw
    .split('\n')
    .filter((l) => l.length > 0)
    .map((l) => JSON.parse(l));
}

type Rec = { idem_key: string; att: number; phase: string; caller_id?: string; wa_msg_id?: string };

/** One log line as the log writes it. */
function line(r: Rec): string {
  return (
    JSON.stringify({
      idem_key: r.idem_key,
      att: r.att,
      phase: r.phase,
      ...(r.caller_id === undefined ? {} : { caller_id: r.caller_id }),
      ...(r.wa_msg_id === undefined ? {} : { wa_msg_id: r.wa_msg_id }),
      at: AT,
    }) + '\n'
  );
}

async function seed(dir: string, text: string): Promise<void> {
  await fsp.mkdir(logDir(dir), { recursive: true });
  await fsp.writeFile(logFile(dir), text);
}

/** CONFIRMED filler lines totalling exactly `bytes` bytes. */
function filler(bytes: number): string {
  const out: string[] = [];
  let left = bytes;
  let i = 0;
  const pad = 'x'.repeat(1000);
  while (left > 2400) {
    const l = line({ idem_key: `pad-${i++}-${pad}`, att: 1, phase: 'CONFIRMED' });
    out.push(l);
    left -= l.length;
  }
  const base = line({ idem_key: `pad-${i}-`, att: 1, phase: 'CONFIRMED' }).length;
  out.push(line({ idem_key: `pad-${i}-${'y'.repeat(left - base)}`, att: 1, phase: 'CONFIRMED' }));
  const text = out.join('');
  assert.equal(text.length, bytes);
  return text;
}

/** Real fs that records each call as `<op>:<file name>`; can fail a write or a datasync. */
function recordingFs(
  ops: string[],
  o: { failWrite?: boolean; failDatasync?: boolean; afterRename?: (b: Uint8Array) => Uint8Array } = {},
): SendLogFs {
  let renamed = false;
  return {
    mkdir: (p, opts) => fsp.mkdir(p, opts),
    rm: async (p, opts) => {
      ops.push(`rm:${basename(p)}`);
      await fsp.rm(p, opts);
    },
    truncate: async (p, len) => {
      ops.push(`truncate:${basename(p)}`);
      await fsp.truncate(p, len);
    },
    rename: async (a, b) => {
      ops.push(`rename:${basename(a)}>${basename(b)}`);
      await fsp.rename(a, b);
      renamed = true;
    },
    readFile: async (p) => {
      ops.push(`readFile:${basename(p)}`);
      const b = await fsp.readFile(p);
      return renamed && o.afterRename ? o.afterRename(b) : b;
    },
    open: async (p, flags) => {
      const name = basename(p);
      ops.push(`open:${name}`);
      if (process.platform === 'win32' && (await exists(p)) && (await fsp.stat(p)).isDirectory()) {
        // Windows cannot open a directory to fsync it; the `platform: 'linux'` tests still see the calls.
        const nope = async () => {
          throw new Error('directory handle');
        };
        return { write: nope, datasync: nope, sync: async () => void ops.push(`sync:${name}`), close: async () => undefined };
      }
      const h = await fsp.open(p, flags);
      return {
        write: async (d: Uint8Array) => {
          ops.push(`write:${name}`);
          if (o.failWrite) {
            await h.write(d.subarray(0, Math.floor(d.length / 2)));
            throw Object.assign(new Error('ENOSPC'), { code: 'ENOSPC' });
          }
          return h.write(d);
        },
        datasync: async () => {
          ops.push(`datasync:${name}`);
          if (o.failDatasync) throw Object.assign(new Error('EIO'), { code: 'EIO' });
          await h.datasync();
        },
        sync: async () => {
          ops.push(`sync:${name}`);
          await h.sync();
        },
        close: () => h.close(),
      };
    },
  };
}

async function open(opts: Parameters<typeof openSendLog>[0]) {
  const r = await openSendLog(opts);
  assert.equal(r.ok, true, r.ok ? '' : r.error);
  if (!r.ok) throw new Error('open failed');
  return r.value;
}

/** Fake core and GOWA that record into one ordered list, plus a hook env. */
function world(order: string[] = []) {
  const counts = { gowa: 0, ack: 0, fail: 0, unknown: 0 };
  const failClasses: string[] = [];
  let n = 0;
  const core: BookingCore = {
    ack: async () => {
      counts.ack++;
      order.push('core.ack');
      return { ok: true, value: null };
    },
    fail: async (_ref, body) => {
      counts.fail++;
      failClasses.push(body.class);
      order.push('core.fail');
      return { ok: true, value: null };
    },
    unknown: async () => {
      counts.unknown++;
      order.push('core.unknown');
      return { ok: true, value: null };
    },
  };
  const gowa: BookingGowa = {
    send: async () => {
      counts.gowa++;
      order.push('gowa.send');
      return { ok: true, gowa_msg_id: `WA-${++n}` };
    },
  };
  const env: BookingEnv = { clock: { now: () => AT }, wait: async () => undefined, signal: NEVER };
  return { counts, failClasses, core, gowa, env };
}

const msg = (outbox_id: number, att = 1): BookingSendMsg => ({
  outbox_id,
  idem_key: `booking_post:${outbox_id}`,
  att,
  payload: { text: 'not logged' },
  lease_deadline_ms: Number.MAX_SAFE_INTEGER,
  stamps: null,
});

describe('send_log', () => {
  it('send_log writes ATTEMPTING, ACCEPTED and CONFIRMED lines with the exact shape', async (t) => {
    const dir = await tempDir(t);
    const ops: string[] = [];
    const log = await open({ data_dir: dir, clock: new FakeClock(START_MS), fs: recordingFs(ops) });
    assert.deepEqual(await log.attempting({ idem_key: 'booking_post:1', att: 1, caller_id: 'c-1' }), { ok: true, value: undefined });
    assert.deepEqual(await log.accepted({ idem_key: 'booking_post:1', att: 1, wa_msg_id: 'WA-1' }), { ok: true, value: undefined });
    assert.deepEqual(await log.confirmed({ idem_key: 'booking_post:1', att: 1 }), { ok: true, value: undefined });
    assert.equal(
      await fsp.readFile(logFile(dir), 'utf8'),
      '{"idem_key":"booking_post:1","att":1,"phase":"ATTEMPTING","caller_id":"c-1","at":"2026-12-05T10:00:00.000Z"}\n' +
        '{"idem_key":"booking_post:1","att":1,"phase":"ACCEPTED","wa_msg_id":"WA-1","at":"2026-12-05T10:00:00.000Z"}\n' +
        '{"idem_key":"booking_post:1","att":1,"phase":"CONFIRMED","at":"2026-12-05T10:00:00.000Z"}\n',
    );
    assert.deepEqual(
      ops.filter((o) => o.startsWith('write:') || o.startsWith('datasync:') || o.startsWith('sync:')),
      ['write:booking.jsonl', 'datasync:booking.jsonl', 'write:booking.jsonl', 'datasync:booking.jsonl', 'write:booking.jsonl'],
    );
  });

  it('send_log records the clock time and no payload', async (t) => {
    const dir = await tempDir(t);
    const clock = new FakeClock(START_MS);
    const log = await open({ data_dir: dir, clock });
    clock.set(START_MS + 1234);
    await log.attempting({ idem_key: 'booking_post:2', att: 3 });
    const [rec] = await lines(dir);
    assert.deepEqual(rec, { idem_key: 'booking_post:2', att: 3, phase: 'ATTEMPTING', at: '2026-12-05T10:00:01.234Z' });
  });

  it('send_log kill after ATTEMPTING: replay gives ATTEMPTING, 0 GOWA calls and 1 /unknown', async (t) => {
    const dir = await tempDir(t);
    const first = await open({ data_dir: dir, clock: new FakeClock(START_MS) });
    await first.attempting({ idem_key: 'booking_post:7', att: 2 });
    const log = await open({ data_dir: dir, clock: new FakeClock(START_MS) });
    assert.deepEqual(await log.replayOpen(), [{ idem_key: 'booking_post:7', att: 2, phase: 'ATTEMPTING' }]);
    const w = world();
    assert.deepEqual(await replayBookingSends(log, w.core, w.env), []);
    assert.deepEqual(w.counts, { gowa: 0, ack: 0, fail: 0, unknown: 1 });
  });

  it('send_log kill after ACCEPTED: replay gives ACCEPTED with wa_msg_id, 1 /ack and 0 GOWA calls', async (t) => {
    const dir = await tempDir(t);
    const first = await open({ data_dir: dir, clock: new FakeClock(START_MS) });
    await first.attempting({ idem_key: 'booking_post:8', att: 1 });
    await first.accepted({ idem_key: 'booking_post:8', att: 1, wa_msg_id: 'WA-8' });
    const log = await open({ data_dir: dir, clock: new FakeClock(START_MS) });
    assert.deepEqual(await log.replayOpen(), [{ idem_key: 'booking_post:8', att: 1, phase: 'ACCEPTED', wa_msg_id: 'WA-8' }]);
    const w = world();
    assert.deepEqual(await replayBookingSends(log, w.core, w.env), []);
    assert.deepEqual(w.counts, { gowa: 0, ack: 1, fail: 0, unknown: 0 });
    assert.deepEqual(await log.replayOpen(), []);
  });

  it('send_log kill after CONFIRMED: replay is empty', async (t) => {
    const dir = await tempDir(t);
    const first = await open({ data_dir: dir, clock: new FakeClock(START_MS) });
    await first.attempting({ idem_key: 'booking_post:9', att: 1 });
    await first.accepted({ idem_key: 'booking_post:9', att: 1, wa_msg_id: 'WA-9' });
    await first.confirmed({ idem_key: 'booking_post:9', att: 1 });
    const log = await open({ data_dir: dir, clock: new FakeClock(START_MS) });
    assert.deepEqual(await log.replayOpen(), []);
    const w = world();
    assert.deepEqual(await replayBookingSends(log, w.core, w.env), []);
    assert.deepEqual(w.counts, { gowa: 0, ack: 0, fail: 0, unknown: 0 });
  });

  it('send_log torn ATTEMPTING last line: key absent, file truncated to the last newline', async (t) => {
    const dir = await tempDir(t);
    const good = line({ idem_key: 'booking_post:1', att: 1, phase: 'ATTEMPTING' }) + line({ idem_key: 'booking_post:1', att: 1, phase: 'CONFIRMED' });
    const torn = line({ idem_key: 'booking_post:2', att: 1, phase: 'ATTEMPTING' }).slice(0, -12);
    await seed(dir, good + torn);
    const log = await open({ data_dir: dir, clock: new FakeClock(START_MS) });
    assert.deepEqual(await log.replayOpen(), []);
    assert.deepEqual(log.refetchDecision({ idem_key: 'booking_post:2', att: 1 }), { action: 'send' });
    assert.equal(await size(logFile(dir)), good.length);
    assert.deepEqual(await log.attempting({ idem_key: 'booking_post:2', att: 1 }), { ok: true, value: undefined });
    assert.equal((await lines(dir)).length, 3);

    const dir2 = await tempDir(t);
    await seed(dir2, torn);
    const only = await open({ data_dir: dir2, clock: new FakeClock(START_MS) });
    assert.deepEqual(await only.replayOpen(), []);
    assert.equal(await size(logFile(dir2)), 0);
  });

  it('send_log torn ACCEPTED last line: key reported as ATTEMPTING', async (t) => {
    const dir = await tempDir(t);
    const good = line({ idem_key: 'booking_post:3', att: 1, phase: 'ATTEMPTING' });
    const torn = line({ idem_key: 'booking_post:3', att: 1, phase: 'ACCEPTED', wa_msg_id: 'WA-3' }).slice(0, -1);
    await seed(dir, good + torn);
    const log = await open({ data_dir: dir, clock: new FakeClock(START_MS) });
    assert.deepEqual(await log.replayOpen(), [{ idem_key: 'booking_post:3', att: 1, phase: 'ATTEMPTING' }]);
    assert.equal(await size(logFile(dir)), good.length);
    const w = world();
    await replayBookingSends(log, w.core, w.env);
    assert.deepEqual(w.counts, { gowa: 0, ack: 0, fail: 0, unknown: 1 });
  });

  it('send_log mid-file garbage or a wrong-shape line gives Corrupt', async (t) => {
    const a = line({ idem_key: 'booking_post:1', att: 1, phase: 'ATTEMPTING' });
    const b = line({ idem_key: 'booking_post:2', att: 1, phase: 'ATTEMPTING' });
    const bad = [
      'not json\n',
      '{"idem_key":"booking_post:3","att":1,"at":"2026-12-05T10:00:00.000Z"}\n',
      '{"idem_key":"booking_post:3","att":1,"phase":"SENT","at":"2026-12-05T10:00:00.000Z"}\n',
      '{"idem_key":"booking_post:3","att":"1","phase":"ATTEMPTING","at":"2026-12-05T10:00:00.000Z"}\n',
      '{"idem_key":"booking_post:3","att":1,"phase":"ACCEPTED","at":"2026-12-05T10:00:00.000Z"}\n',
      '{"idem_key":"booking_post:3","att":1,"phase":"ATTEMPTING","text":"hi","at":"2026-12-05T10:00:00.000Z"}\n',
      '[]\n',
    ];
    for (const g of bad) {
      const dir = await tempDir(t);
      await seed(dir, a + g + b);
      const before = await fsp.readFile(logFile(dir), 'utf8');
      assert.deepEqual(await openSendLog({ data_dir: dir, clock: new FakeClock(START_MS) }), { ok: false, error: 'Corrupt' }, g);
      assert.equal(await fsp.readFile(logFile(dir), 'utf8'), before);
    }
  });

  it('send_log rotation at ROTATE_BYTES keeps open keys, drops CONFIRMED keys and removes the tmp', async (t) => {
    assert.equal(ROTATE_BYTES, 10 * 1024 * 1024);
    const open1 = line({ idem_key: 'booking_post:o1', att: 2, phase: 'ATTEMPTING', caller_id: 'c-9' });
    const open2 = line({ idem_key: 'booking_post:o2', att: 1, phase: 'ACCEPTED', wa_msg_id: 'WA-o2' });

    // At open: the file is already at the threshold.
    const dir = await tempDir(t);
    const ops: string[] = [];
    await seed(dir, open1 + filler(ROTATE_BYTES - open1.length - open2.length) + open2);
    assert.equal(await size(logFile(dir)), ROTATE_BYTES);
    const log = await open({ data_dir: dir, clock: new FakeClock(START_MS), fs: recordingFs(ops), platform: 'linux' });
    assert.equal(await fsp.readFile(logFile(dir), 'utf8'), open1 + open2);
    assert.equal(await exists(tmpFile(dir)), false);
    assert.ok(ops.includes('datasync:booking.jsonl.tmp') || ops.includes('sync:booking.jsonl.tmp'), ops.join(' '));
    const renameAt = ops.indexOf('rename:booking.jsonl.tmp>booking.jsonl');
    assert.ok(renameAt > 0, ops.join(' '));
    assert.deepEqual(ops.slice(renameAt + 1, renameAt + 3), ['open:send_log', 'sync:send_log']);
    assert.deepEqual(log.refetchDecision({ idem_key: 'pad-0-' + 'x'.repeat(1000), att: 1 }), { action: 'send' });
    assert.deepEqual(await log.attempting({ idem_key: 'booking_post:n', att: 1 }), { ok: true, value: undefined });
    assert.equal((await lines(dir)).length, 3);
    const again = await open({ data_dir: dir, clock: new FakeClock(START_MS), platform: 'linux' });
    assert.deepEqual(await again.replayOpen(), [
      { idem_key: 'booking_post:o1', att: 2, phase: 'ATTEMPTING' },
      { idem_key: 'booking_post:o2', att: 1, phase: 'ACCEPTED', wa_msg_id: 'WA-o2' },
      { idem_key: 'booking_post:n', att: 1, phase: 'ATTEMPTING' },
    ]);

    // After an append that crosses the threshold (non-Windows).
    const dir2 = await tempDir(t);
    const ops2: string[] = [];
    await seed(dir2, open1 + filler(ROTATE_BYTES - open1.length - 50));
    const log2 = await open({ data_dir: dir2, clock: new FakeClock(START_MS), fs: recordingFs(ops2), platform: 'linux' });
    assert.equal(ops2.some((o) => o.startsWith('rename:')), false);
    assert.deepEqual(await log2.attempting({ idem_key: 'booking_post:cross', att: 1 }), { ok: true, value: undefined });
    assert.ok(ops2.includes('rename:booking.jsonl.tmp>booking.jsonl'), ops2.join(' '));
    assert.equal(await fsp.readFile(logFile(dir2), 'utf8'), open1 + line({ idem_key: 'booking_post:cross', att: 1, phase: 'ATTEMPTING' }));
    assert.equal(await exists(tmpFile(dir2)), false);
    assert.deepEqual(await log2.accepted({ idem_key: 'booking_post:cross', att: 1, wa_msg_id: 'WA-x' }), { ok: true, value: undefined });
    assert.equal((await lines(dir2)).length, 3);
  });

  it('send_log win32 rotation runs only at open, with the reopen check', async (t) => {
    const open1 = line({ idem_key: 'booking_post:w1', att: 1, phase: 'ATTEMPTING' });
    const dir = await tempDir(t);
    await seed(dir, open1 + filler(ROTATE_BYTES - open1.length - 50));
    const ops: string[] = [];
    const log = await open({ data_dir: dir, clock: new FakeClock(START_MS), fs: recordingFs(ops), platform: 'win32' });
    assert.deepEqual(await log.attempting({ idem_key: 'booking_post:w2', att: 1 }), { ok: true, value: undefined });
    assert.ok((await size(logFile(dir))) >= ROTATE_BYTES);
    assert.equal(ops.some((o) => o.startsWith('rename:')), false, 'no rotation after an append on win32');

    const ops2: string[] = [];
    const reopened = await open({ data_dir: dir, clock: new FakeClock(START_MS), fs: recordingFs(ops2), platform: 'win32' });
    const renameAt = ops2.indexOf('rename:booking.jsonl.tmp>booking.jsonl');
    assert.ok(renameAt > 0, ops2.join(' '));
    assert.equal(ops2[renameAt + 1], 'readFile:booking.jsonl', 'reopen check after the rename');
    assert.equal(ops2.includes('open:send_log'), false, 'no directory fsync on win32');
    assert.equal(
      await fsp.readFile(logFile(dir), 'utf8'),
      open1 + line({ idem_key: 'booking_post:w2', att: 1, phase: 'ATTEMPTING' }),
    );
    assert.equal(await exists(tmpFile(dir)), false);
    assert.equal((await reopened.replayOpen()).length, 2);

    // A reopen that does not give back the same open set fails closed.
    const dir2 = await tempDir(t);
    await seed(dir2, open1 + filler(ROTATE_BYTES - open1.length));
    const ops3: string[] = [];
    const broken = recordingFs(ops3, { afterRename: () => new Uint8Array(0) });
    assert.deepEqual(
      await openSendLog({ data_dir: dir2, clock: new FakeClock(START_MS), fs: broken, platform: 'win32' }),
      { ok: false, error: 'Corrupt' },
    );
  });

  it('send_log deletes a leftover tmp before reading', async (t) => {
    const dir = await tempDir(t);
    const a = line({ idem_key: 'booking_post:1', att: 1, phase: 'ATTEMPTING' });
    await seed(dir, a);
    await fsp.writeFile(tmpFile(dir), 'half a rotation');
    const ops: string[] = [];
    const log = await open({ data_dir: dir, clock: new FakeClock(START_MS), fs: recordingFs(ops) });
    assert.equal(await exists(tmpFile(dir)), false);
    assert.ok(ops.indexOf('rm:booking.jsonl.tmp') < ops.indexOf('readFile:booking.jsonl'), ops.join(' '));
    assert.equal(ops.indexOf('rm:booking.jsonl.tmp') >= 0, true);
    assert.deepEqual(await log.replayOpen(), [{ idem_key: 'booking_post:1', att: 1, phase: 'ATTEMPTING' }]);
    assert.equal(await fsp.readFile(logFile(dir), 'utf8'), a);
  });

  it('send_log index cap evicts CONFIRMED oldest-first and gives Full when every key is open', async (t) => {
    assert.equal(INDEX_CAP, 1000);
    const dir = await tempDir(t);
    // c1 starts first but c0 is confirmed first, so c0 is the oldest CONFIRMED entry.
    let text =
      line({ idem_key: 'c1', att: 1, phase: 'ATTEMPTING' }) +
      line({ idem_key: 'c0', att: 1, phase: 'ATTEMPTING' }) +
      line({ idem_key: 'c0', att: 1, phase: 'CONFIRMED' }) +
      line({ idem_key: 'c1', att: 1, phase: 'CONFIRMED' });
    for (let i = 0; i < INDEX_CAP - 2; i++) text += line({ idem_key: `open-${i}`, att: 1, phase: 'ATTEMPTING' });
    await seed(dir, text);
    const log = await open({ data_dir: dir, clock: new FakeClock(START_MS) });
    assert.equal((await log.replayOpen()).length, INDEX_CAP - 2);

    assert.deepEqual(await log.attempting({ idem_key: 'new-1', att: 1 }), { ok: true, value: undefined });
    assert.deepEqual(log.refetchDecision({ idem_key: 'c0', att: 1 }), { action: 'send' });
    assert.deepEqual(log.refetchDecision({ idem_key: 'c1', att: 1 }), { action: 'skip', restart: 'none', att: 1 });
    assert.deepEqual(await log.attempting({ idem_key: 'new-2', att: 1 }), { ok: true, value: undefined });
    assert.deepEqual(log.refetchDecision({ idem_key: 'c1', att: 1 }), { action: 'send' });

    const before = await size(logFile(dir));
    assert.deepEqual(await log.attempting({ idem_key: 'new-3', att: 1 }), { ok: false, error: 'Full' });
    assert.equal(await size(logFile(dir)), before);
    assert.deepEqual(log.refetchDecision({ idem_key: 'new-3', att: 1 }), { action: 'send' });
    // A known open key can still move on; closing one frees a slot.
    assert.deepEqual(await log.confirmed({ idem_key: 'open-0', att: 1 }), { ok: true, value: undefined });
    assert.deepEqual(await log.attempting({ idem_key: 'new-3', att: 1 }), { ok: true, value: undefined });
  });

  it('send_log fsync failure on ATTEMPTING gives FsyncFailed, keeps the file length and makes no GOWA call', async (t) => {
    for (const fail of [{ failDatasync: true }, { failWrite: true }]) {
      const dir = await tempDir(t);
      const a = line({ idem_key: 'booking_post:1', att: 1, phase: 'ATTEMPTING' });
      await seed(dir, a);
      const log = await open({ data_dir: dir, clock: new FakeClock(START_MS), fs: recordingFs([], fail) });
      assert.deepEqual(await log.attempting({ idem_key: 'booking_post:2', att: 1 }), { ok: false, error: 'FsyncFailed' });
      assert.equal(await size(logFile(dir)), a.length);
      assert.deepEqual(log.refetchDecision({ idem_key: 'booking_post:2', att: 1 }), { action: 'send' });
      assert.deepEqual(await log.replayOpen(), [{ idem_key: 'booking_post:1', att: 1, phase: 'ATTEMPTING' }]);

      const w = world();
      assert.notEqual(await sendBookingPost(log, w.core, w.gowa, msg(3), w.env), null);
      assert.deepEqual(w.counts, { gowa: 0, ack: 0, fail: 1, unknown: 0 });
      assert.deepEqual(w.failClasses, ['local_log']);
      assert.equal(await size(logFile(dir)), a.length);
    }

    // A failed ACCEPTED leaves the key ATTEMPTING.
    const dir = await tempDir(t);
    const ok = await open({ data_dir: dir, clock: new FakeClock(START_MS) });
    await ok.attempting({ idem_key: 'booking_post:4', att: 1 });
    const len = await size(logFile(dir));
    const failing = await open({ data_dir: dir, clock: new FakeClock(START_MS), fs: recordingFs([], { failDatasync: true }) });
    assert.deepEqual(await failing.accepted({ idem_key: 'booking_post:4', att: 1, wa_msg_id: 'WA-4' }), { ok: false, error: 'FsyncFailed' });
    assert.equal(await size(logFile(dir)), len);
    assert.deepEqual(await failing.replayOpen(), [{ idem_key: 'booking_post:4', att: 1, phase: 'ATTEMPTING' }]);
  });

  it('send_log open never throws: an unreadable log gives FsyncFailed', async (t) => {
    const dir = await tempDir(t);
    const fs: SendLogFs = {
      ...recordingFs([]),
      readFile: async () => {
        throw Object.assign(new Error('EACCES'), { code: 'EACCES' });
      },
    };
    assert.deepEqual(await openSendLog({ data_dir: dir, clock: new FakeClock(START_MS), fs }), { ok: false, error: 'FsyncFailed' });
  });

  it('send_log order violations give Corrupt and write nothing', async (t) => {
    const dir = await tempDir(t);
    const log = await open({ data_dir: dir, clock: new FakeClock(START_MS) });
    const k = 'booking_post:5';
    const corrupt = { ok: false, error: 'Corrupt' };
    assert.deepEqual(await log.accepted({ idem_key: k, att: 1, wa_msg_id: 'WA' }), corrupt);
    assert.deepEqual(await log.confirmed({ idem_key: k, att: 1 }), corrupt);
    await log.attempting({ idem_key: k, att: 2 });
    const len = await size(logFile(dir));
    assert.deepEqual(await log.attempting({ idem_key: k, att: 2 }), corrupt);
    assert.deepEqual(await log.attempting({ idem_key: k, att: 1 }), corrupt);
    assert.deepEqual(await log.accepted({ idem_key: k, att: 1, wa_msg_id: 'WA' }), corrupt);
    assert.deepEqual(await log.confirmed({ idem_key: k, att: 3 }), corrupt);
    assert.equal(await size(logFile(dir)), len);
    assert.deepEqual(await log.confirmed({ idem_key: k, att: 2 }), { ok: true, value: undefined });
    assert.deepEqual(await log.confirmed({ idem_key: k, att: 2 }), corrupt);
    assert.deepEqual(await log.accepted({ idem_key: k, att: 2, wa_msg_id: 'WA' }), corrupt);
    // FR-145: a retry with a higher att is a new attempt.
    assert.deepEqual(await log.attempting({ idem_key: k, att: 3 }), { ok: true, value: undefined });
  });

  it('send_log refetchDecision skips a logged booking item in every phase and sends a higher att', async (t) => {
    const dir = await tempDir(t);
    const log = await open({ data_dir: dir, clock: new FakeClock(START_MS) });
    await log.attempting({ idem_key: 'a', att: 1 });
    await log.attempting({ idem_key: 'b', att: 2 });
    await log.accepted({ idem_key: 'b', att: 2, wa_msg_id: 'WA-b' });
    await log.attempting({ idem_key: 'c', att: 1 });
    await log.confirmed({ idem_key: 'c', att: 1 });
    assert.deepEqual(log.refetchDecision({ idem_key: 'a', att: 1 }), { action: 'skip', restart: 'unknown', att: 1 });
    assert.deepEqual(log.refetchDecision({ idem_key: 'b', att: 2 }), { action: 'skip', restart: 'ack', att: 2, wa_msg_id: 'WA-b' });
    assert.deepEqual(log.refetchDecision({ idem_key: 'b', att: 1 }), { action: 'skip', restart: 'ack', att: 2, wa_msg_id: 'WA-b' });
    assert.deepEqual(log.refetchDecision({ idem_key: 'c', att: 1 }), { action: 'skip', restart: 'none', att: 1 });
    assert.deepEqual(log.refetchDecision({ idem_key: 'c', att: 2 }), { action: 'send' });
    assert.deepEqual(log.refetchDecision({ idem_key: 'a', att: 2 }), { action: 'send' });
    assert.deepEqual(log.refetchDecision({ idem_key: 'z', att: 1 }), { action: 'send' });
  });

  it('send_log a re-fetched logged booking item makes 0 GOWA calls', async (t) => {
    const dir = await tempDir(t);
    const log = await open({ data_dir: dir, clock: new FakeClock(START_MS) });
    const w = world();
    // A caller that asks the log before it sends, and maps skip to its restart action.
    const refetch = async (m: BookingSendMsg) => {
      const d = log.refetchDecision({ idem_key: m.idem_key, att: m.att });
      if (d.action === 'send') return sendBookingPost(log, w.core, w.gowa, m, w.env);
      const ref = { idem_key: m.idem_key, attempt_no: d.att, outbox_id: m.outbox_id };
      if (d.restart === 'unknown') await w.core.unknown(ref, { reason: 'refetch', phase: 'ATTEMPTING', attempt_no: d.att });
      if (d.restart === 'ack' && d.wa_msg_id !== undefined) {
        await w.core.ack(ref, { gowa_msg_id: d.wa_msg_id, sent_at: AT, t0: AT, t1: AT, t7: AT });
      }
      return null;
    };
    assert.equal(await sendBookingPost(log, w.core, w.gowa, msg(1), w.env), null);
    await log.attempting({ idem_key: 'booking_post:2', att: 1 });
    await log.attempting({ idem_key: 'booking_post:3', att: 1 });
    await log.accepted({ idem_key: 'booking_post:3', att: 1, wa_msg_id: 'WA-3' });
    const base = { ...w.counts };
    for (const id of [1, 2, 3]) assert.equal(await refetch(msg(id)), null);
    assert.equal(w.counts.gowa - base.gowa, 0);
    assert.equal(w.counts.unknown - base.unknown, 1);
    assert.equal(w.counts.ack - base.ack, 1);
    assert.equal(w.failClasses.length, 0, 'a skipped item never posts /fail local_log');
    // A higher att (FR-145 retry) is sent.
    assert.equal(await refetch(msg(2, 2)), null);
    assert.equal(w.counts.gowa - base.gowa, 1);
  });

  it('send_log ATTEMPTING is written and datasynced before the GOWA call on every booking send', async (t) => {
    const dir = await tempDir(t);
    const order: string[] = [];
    const log = await open({ data_dir: dir, clock: new FakeClock(START_MS), fs: recordingFs(order) });
    const w = world(order);
    order.length = 0;
    for (const id of [11, 12, 13]) assert.equal(await sendBookingPost(log, w.core, w.gowa, msg(id), w.env), null);
    const seen = order
      .filter((o) => o === 'write:booking.jsonl' || o === 'datasync:booking.jsonl' || o === 'gowa.send')
      .map((o) => o.replace(':booking.jsonl', ''));
    const one = ['write', 'datasync', 'gowa.send', 'write', 'datasync', 'write'];
    assert.deepEqual(seen, [...one, ...one, ...one]);
    assert.equal(w.counts.gowa, 3);
    assert.deepEqual(await log.replayOpen(), []);
  });
});
