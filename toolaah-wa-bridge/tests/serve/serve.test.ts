// CR-154 (D-634): startServe on the sources. Real queue in a temp dir, FakeClock, a fake core and a
// fake GOWA on 127.0.0.1:0.
import assert from 'node:assert/strict';
import * as fsp from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';

import { FakeClock } from '../../src/clock.ts';
import { startServe, type Fallback, type Serve } from '../../src/serve/index.ts';
import { fakeCore, fakeServer, gowaGroupMessage, inbounds, reply, until, type FakeServer } from './helpers.ts';

const TOKEN = 'tok-CR154-serve-dummy';

type Ctx = { after(fn: () => Promise<void> | void): void };

interface Fixture {
  serve: Serve;
  base: string;
  core: FakeServer;
  queueDir: string;
  logs: string[];
  fallbackHits: string[];
}

async function fixture(t: Ctx): Promise<Fixture> {
  const root = await fsp.mkdtemp(join(tmpdir(), 'wa-bridge-serve-'));
  const queueDir = join(root, 'waqueue');
  const tokenFile = join(root, 'core_bridge_token');
  await fsp.writeFile(tokenFile, `${TOKEN}\n`);
  const core = await fakeCore();
  const gowa = await fakeServer((_, res) => reply(res, 200, { code: 'SUCCESS', results: { message_id: 'G1' } }));
  const logs: string[] = [];
  const fallbackHits: string[] = [];
  const fallback: Fallback = (req, res) => {
    fallbackHits.push(`${req.method} ${req.url}`);
    reply(res, 418, { error: 'fallback' });
  };
  const started = await startServe({
    host: '127.0.0.1',
    port: 0,
    queueDir,
    coreUrl: core.url,
    tokenFile,
    gowaUrl: gowa.url,
    clock: new FakeClock(1_797_000_000_000),
    fallback,
    log: (line) => logs.push(line),
  });
  assert.ok(started.ok, `startServe failed: ${JSON.stringify(started)}`);
  const serve = started.value;
  t.after(async () => {
    await serve.close();
    await core.close();
    await gowa.close();
    await fsp.rm(root, { recursive: true, force: true });
  });
  return { serve, base: `http://127.0.0.1:${serve.address.port}`, core, queueDir, logs, fallbackHits };
}

function postWebhook(base: string, body: string): Promise<Response> {
  return fetch(`${base}/webhook`, { method: 'POST', headers: { 'content-type': 'application/json' }, body });
}

test('7a: a GOWA group message gets 200 QUEUED and reaches core inbound with the bearer and Idempotency-Key', async (t) => {
  const f = await fixture(t);
  const r = await postWebhook(f.base, JSON.stringify(gowaGroupMessage('CR154T1')));
  assert.equal(r.status, 200);
  assert.deepEqual(await r.json(), { msg_id: 'CR154T1', state: 'QUEUED' });
  await until(() => inbounds(f.core).length === 1, 'the inbound POST');
  const [seen] = inbounds(f.core);
  assert.equal(seen.method, 'POST');
  assert.equal(seen.headers.authorization, `Bearer ${TOKEN}`);
  assert.equal(seen.headers['idempotency-key'], 'CR154T1');
  const body = JSON.parse(seen.body.toString('utf8')) as Record<string, unknown>;
  assert.equal(body.msg_id, 'CR154T1');
  assert.equal(body.chat_jid, '120363000000000000@g.us');
});

test('7b: a non-JSON body gets 400 invalid_json and a body with no message gets 400 invalid_payload', async (t) => {
  const f = await fixture(t);
  const notJson = await postWebhook(f.base, 'not json');
  assert.equal(notJson.status, 400);
  assert.deepEqual(await notJson.json(), { error: 'invalid_json' });
  const { message: _drop, ...noMessage } = gowaGroupMessage('CR154T2');
  const noMsg = await postWebhook(f.base, JSON.stringify(noMessage));
  assert.equal(noMsg.status, 400);
  assert.deepEqual(await noMsg.json(), { error: 'invalid_payload' });
  assert.equal(inbounds(f.core).length, 0);
});

test('7c: the same msg_id twice gets 200 both times, one QUEUED line and one inbound POST', async (t) => {
  const f = await fixture(t);
  const body = JSON.stringify(gowaGroupMessage('CR154T3'));
  for (let i = 0; i < 2; i++) {
    const r = await postWebhook(f.base, body);
    assert.equal(r.status, 200);
    assert.deepEqual(await r.json(), { msg_id: 'CR154T3', state: 'QUEUED' });
  }
  await until(() => inbounds(f.core).length >= 1, 'the inbound POST');
  await new Promise((r) => setTimeout(r, 200));
  assert.equal(inbounds(f.core).length, 1);
  const lines = (await fsp.readFile(join(f.queueDir, 'queue.log'), 'utf8')).split('\n').filter(Boolean);
  const queued = lines.map((l) => JSON.parse(l) as { k: string; msg_id: string }).filter((r) => r.k === 'Q');
  assert.deepEqual(
    queued.map((r) => r.msg_id),
    ['CR154T3'],
  );
});

test('7d: GET /webhook gets 405 with Allow: POST; an unknown path reaches the fallback', async (t) => {
  const f = await fixture(t);
  const get = await fetch(`${f.base}/webhook`);
  assert.equal(get.status, 405);
  assert.equal(get.headers.get('allow'), 'POST');
  assert.deepEqual(await get.json(), { error: 'method_not_allowed' });
  const other = await fetch(`${f.base}/somewhere?x=1`);
  assert.equal(other.status, 418);
  await other.text();
  assert.deepEqual(f.fallbackHits, ['GET /somewhere?x=1']);
});

test('startServe with a missing token file returns token_file_unreadable and opens no socket', async () => {
  const root = await fsp.mkdtemp(join(tmpdir(), 'wa-bridge-serve-'));
  try {
    const started = await startServe({
      host: '127.0.0.1',
      port: 0,
      queueDir: join(root, 'waqueue'),
      coreUrl: 'http://127.0.0.1:9',
      tokenFile: join(root, 'missing'),
      gowaUrl: 'http://127.0.0.1:9',
      clock: new FakeClock(1_797_000_000_000),
      fallback: () => undefined,
      log: () => undefined,
    });
    assert.deepEqual(started, { ok: false, error: { kind: 'token_file_unreadable', code: 'ENOENT' } });
  } finally {
    await fsp.rm(root, { recursive: true, force: true });
  }
});
