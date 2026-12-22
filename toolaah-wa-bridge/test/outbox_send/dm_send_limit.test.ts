// #964 and #966 tests. All time comes from FakeClock; no test waits on host time.
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';

import { FakeClock } from '../../src/clock.ts';
import { createDmSendLimit, dmLimitKey } from '../../src/outbox_send/dm_send_limit.ts';
import { DM_GLOBAL_MAX, DM_PER_RECIPIENT_MAX, DM_WINDOW_MS } from '../../src/outbox_send/index.ts';

const T = Date.UTC(2026, 11, 22, 9, 0, 0);
const jid = (n: number) => `u${n}@s.whatsapp.net`;

describe('dm_send_limit', () => {
  it('has the #964 numbers', () => {
    assert.equal(DM_WINDOW_MS, 60000);
    assert.equal(DM_PER_RECIPIENT_MAX, 5);
    assert.equal(DM_GLOBAL_MAX, 30);
  });

  it('allows DM_PER_RECIPIENT_MAX sends to one jid, then refuses with recipient', () => {
    const limit = createDmSendLimit(new FakeClock(T));
    for (let i = 0; i < DM_PER_RECIPIENT_MAX; i++) assert.equal(limit.take(jid(1)), 'ok');
    assert.equal(limit.take(jid(1)), 'recipient');
    assert.equal(limit.take(jid(2)), 'ok');
    assert.deepEqual(limit.size(), { recipients: 2, sends: DM_PER_RECIPIENT_MAX + 1 });
  });

  it('refuses with global once DM_GLOBAL_MAX sends are in the window', () => {
    const limit = createDmSendLimit(new FakeClock(T));
    for (let i = 0; i < DM_GLOBAL_MAX; i++) assert.equal(limit.take(jid(i % 10)), 'ok');
    assert.equal(limit.take(jid(99)), 'global');
    assert.deepEqual(limit.size(), { recipients: 10, sends: DM_GLOBAL_MAX });
  });

  it('checks the recipient limit before the global one', () => {
    const limit = createDmSendLimit(new FakeClock(T));
    for (let i = 0; i < DM_GLOBAL_MAX; i++) limit.take(jid(Math.floor(i / DM_PER_RECIPIENT_MAX)));
    assert.equal(limit.take(jid(0)), 'recipient');
    assert.equal(limit.take(jid(50)), 'global');
  });

  it('slides: a send counts while now - t < DM_WINDOW_MS', async () => {
    const clock = new FakeClock(T);
    const limit = createDmSendLimit(clock);
    for (let i = 0; i < DM_PER_RECIPIENT_MAX; i++) limit.take(jid(1));
    await clock.advance(DM_WINDOW_MS - 1);
    assert.equal(limit.take(jid(1)), 'recipient');
    await clock.advance(1);
    assert.equal(limit.take(jid(1)), 'ok');
  });

  it('does not record refused attempts, so they never extend the lockout', async () => {
    const clock = new FakeClock(T);
    const limit = createDmSendLimit(clock);
    for (let i = 0; i < DM_PER_RECIPIENT_MAX; i++) limit.take(jid(1));
    for (let i = 0; i < 100; i++) {
      await clock.advance(100);
      assert.equal(limit.take(jid(1)), 'recipient');
    }
    assert.deepEqual(limit.size(), { recipients: 1, sends: DM_PER_RECIPIENT_MAX });
    await clock.advance(DM_WINDOW_MS - 100 * 100);
    assert.equal(limit.take(jid(1)), 'ok');
  });

  it('keeps bounded state for 1000 distinct jids and drops expired recipients', async () => {
    const clock = new FakeClock(T);
    const limit = createDmSendLimit(clock);
    for (let i = 0; i < 1000; i++) limit.take(jid(i));
    assert.ok(limit.size().sends <= DM_GLOBAL_MAX);
    assert.ok(limit.size().recipients <= DM_GLOBAL_MAX);
    await clock.advance(DM_WINDOW_MS);
    assert.equal(limit.take(jid(5000)), 'ok');
    assert.deepEqual(limit.size(), { recipients: 1, sends: 1 });
  });
});

describe('dm_limit_key (#966)', () => {
  it('lowercases and strips :device for @s.whatsapp.net and @lid', () => {
    assert.equal(dmLimitKey('user:5@s.whatsapp.net'), 'user@s.whatsapp.net');
    assert.equal(dmLimitKey('USER@s.whatsapp.net'), 'user@s.whatsapp.net');
    assert.equal(dmLimitKey('user@S.WHATSAPP.NET'), 'user@s.whatsapp.net');
    assert.equal(dmLimitKey('user@s.whatsapp.net'), 'user@s.whatsapp.net');
    assert.equal(dmLimitKey('123:7@LID'), '123@lid');
    assert.equal(dmLimitKey('123@lid'), '123@lid');
  });

  it('returns null for groups, other servers and a jid with no @', () => {
    for (const j of ['g@g.us', 'G@G.US', 'x@broadcast', 'x@newsletter', 'x@c.us', 'no-at-sign']) {
      assert.equal(dmLimitKey(j), null, j);
    }
  });
});
