// CR-209: the shadow_suppressed.log store, through the queue's QueueFs seam.
import assert from 'node:assert/strict';
import * as fsp from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';

import { SHADOW_LOG_FILE, openShadowSuppressed } from '../../src/live/shadow_store.ts';
import type { QueueFs } from '../../src/webhook_queue/index.ts';

type Ctx = { after(fn: () => Promise<void>): void };

async function tempDir(t: Ctx): Promise<string> {
  const dir = await fsp.mkdtemp(join(tmpdir(), 'wa-bridge-shadow-'));
  t.after(() => fsp.rm(dir, { recursive: true, force: true }));
  return dir;
}

const read = (dir: string): Promise<string> => fsp.readFile(join(dir, SHADOW_LOG_FILE), 'utf8');

test('shadow_store: mark resolves only after the id is written and fsynced', async (t) => {
  const dir = await tempDir(t);
  const events: string[] = [];
  const fs: QueueFs = {
    ...fsp,
    open: (async (path: string, flags?: string) => {
      const handle = await fsp.open(path, flags);
      const write = handle.write.bind(handle) as (b: Uint8Array) => Promise<unknown>;
      const sync = handle.sync.bind(handle);
      handle.write = (async (b: Uint8Array) => {
        events.push(`write ${new TextDecoder().decode(b).trim()}`);
        return write(b);
      }) as typeof handle.write;
      handle.sync = async () => {
        events.push('sync');
        return sync();
      };
      return handle;
    }) as QueueFs['open'],
  };
  const store = await openShadowSuppressed(dir, fs);
  assert.equal(store.has(7), false);
  await store.mark(7).then(() => events.push('resolved'));
  assert.deepEqual(events, ['write 7', 'sync', 'resolved']);
  assert.equal(store.has(7), true);
  await store.mark(7);
  assert.equal(events.length, 3, 'a repeated id writes nothing');
  assert.equal(await read(dir), '7\n');
});

test('shadow_store: marks survive a reopen; concurrent marks are serialised', async (t) => {
  const dir = await tempDir(t);
  const first = await openShadowSuppressed(dir);
  await Promise.all([first.mark(11), first.mark(12), first.mark(11), first.mark(13)]);
  const again = await openShadowSuppressed(dir);
  for (const id of [11, 12, 13]) assert.equal(again.has(id), true, `${id} after reopen`);
  assert.equal(again.has(14), false);
  assert.deepEqual((await read(dir)).split('\n').filter(Boolean).sort(), ['11', '12', '13']);
});

test('shadow_store: on open a torn last line is cut and non-ids are skipped', async (t) => {
  const dir = await tempDir(t);
  await fsp.writeFile(join(dir, SHADOW_LOG_FILE), '5\njunk\n0\n-3\n6.5\n007\n8\n12');
  const store = await openShadowSuppressed(dir);
  assert.equal(store.has(5), true);
  assert.equal(store.has(7), true, '007 is id 7');
  assert.equal(store.has(8), true);
  for (const id of [0, 3, 6, 12]) assert.equal(store.has(id), false, `${id}`);
  assert.equal(await read(dir), '5\njunk\n0\n-3\n6.5\n007\n8\n', 'torn line cut');
  await store.mark(12);
  assert.equal((await read(dir)).endsWith('8\n12\n'), true);
});

test('shadow_store: a rejected write rejects mark and records nothing', async (t) => {
  const dir = await tempDir(t);
  let fail = false;
  const fs: QueueFs = {
    ...fsp,
    open: (async (path: string, flags?: string) => {
      const handle = await fsp.open(path, flags);
      if (fail) {
        handle.write = (async () => {
          throw Object.assign(new Error('injected write failure'), { code: 'EIO' });
        }) as typeof handle.write;
      }
      return handle;
    }) as QueueFs['open'],
  };
  const store = await openShadowSuppressed(dir, fs);
  fail = true;
  await assert.rejects(store.mark(9), { code: 'EIO' });
  assert.equal(store.has(9), false);
  fail = false;
  await store.mark(10);
  assert.equal(await read(dir), '10\n', 'a later mark still goes through');
});
