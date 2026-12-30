// CR-209 (closes #798): the compiled production entry, `prod.js --config <site.toml>`. The package
// is compiled into a temp outDir as main_live.test.ts does, with the package's node_modules linked
// in for smol-toml. A fake core and a fake GOWA on 127.0.0.1:0; placeholder JIDs, dummy token.
import assert from 'node:assert/strict';
import { spawn, spawnSync, type ChildProcess } from 'node:child_process';
import * as fsp from 'node:fs/promises';
import type { ServerResponse } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, before, test } from 'node:test';
import { fileURLToPath } from 'node:url';

import { GROUP_CHAT, fakeServer, gowaGroupMessage, inbounds, reply, until, type FakeServer } from './helpers.ts';

const PKG = fileURLToPath(new URL('../..', import.meta.url));
const TSC = join(PKG, 'node_modules', 'typescript', 'bin', 'tsc');
const READY = /^toolaah-wa-bridge listening on 127\.0\.0\.1:(\d+) outbound=(shadow|enabled)$/m;
const TOKEN = 'tok-CR209-prod-dummy-do-not-leak';
const DM_CHAT = '919800000001@s.whatsapp.net';
const SHADOW_LOG = 'shadow_suppressed.log';

let out = '';
let root = '';

before(async () => {
  out = await fsp.mkdtemp(join(tmpdir(), 'wa-bridge-prod-'));
  const r = spawnSync(process.execPath, [TSC, '-p', 'tsconfig.json', '--outDir', out], {
    cwd: PKG,
    encoding: 'utf8',
  });
  assert.equal(r.status, 0, `tsc failed:\n${r.stdout}\n${r.stderr}`);
  await fsp.writeFile(join(out, 'package.json'), '{"type":"module"}\n');
  await fsp.symlink(join(PKG, 'node_modules'), join(out, 'node_modules'), 'junction');
  root = await fsp.mkdtemp(join(tmpdir(), 'wa-bridge-prod-run-'));
});

after(async () => {
  await fsp.rm(out, { recursive: true, force: true });
  await fsp.rm(root, { recursive: true, force: true });
});

type Ctx = { after(fn: () => Promise<void> | void): void };

interface Core extends FakeServer {
  /** Answers the waiting outbox long-poll with `items`, or the next poll. */
  push(items: unknown[]): void;
  acks(): string[];
}

/** A fake core: inbound 202 with eyes, an outbox long-poll fed by `push`, and 200 acks. */
async function fakeCore(t: Ctx): Promise<Core> {
  const pages: unknown[][] = [];
  const waiting: ServerResponse[] = [];
  let n = 0;
  const answer = (res: ServerResponse, items: unknown[]) => {
    n += 1;
    reply(res, 200, { items, next_cursor: `c${n}` });
  };
  const server = await fakeServer((seen, res) => {
    if (seen.path === '/v1/wa/inbound') reply(res, 202, { state: 'IN_PROGRESS', eyes: true });
    else if (seen.path === '/v1/wa/outbox') {
      const page = pages.shift();
      if (page) answer(res, page);
      else waiting.push(res);
    } else if (/^\/v1\/wa\/outbox\/\d+\/ack$/.test(seen.path)) reply(res, 200, {});
    else reply(res, 404, {});
  });
  t.after(() => server.close());
  return {
    ...server,
    push(items) {
      for (let res = waiting.shift(); res; res = waiting.shift()) {
        if (!res.destroyed && res.socket !== null && !res.socket.destroyed) {
          answer(res, items);
          return;
        }
      }
      pages.push(items);
    },
    acks: () => server.seen.filter((s) => s.path.endsWith('/ack')).map((s) => s.path),
  };
}

/** A fake GOWA that records every request and answers each as a successful send. */
async function fakeGowa(t: Ctx): Promise<FakeServer> {
  let n = 0;
  const gowa = await fakeServer((_, res) => {
    n += 1;
    reply(res, 200, { code: 'SUCCESS', results: { message_id: `GOWA-${n}` } });
  });
  t.after(() => gowa.close());
  return gowa;
}

interface Run {
  child: ChildProcess;
  stdout: () => string;
  stderr: () => string;
  exited: Promise<number | null>;
}

function run(t: Ctx, args: string[]): Run {
  const child = spawn(process.execPath, [join(out, 'prod.js'), ...args], { stdio: ['ignore', 'pipe', 'pipe'] });
  let stdout = '';
  let stderr = '';
  child.stdout?.setEncoding('utf8').on('data', (s: string) => (stdout += s));
  child.stderr?.setEncoding('utf8').on('data', (s: string) => (stderr += s));
  const exited = new Promise<number | null>((resolve) => child.on('exit', (code) => resolve(code)));
  t.after(() => {
    if (child.exitCode === null && child.signalCode === null) child.kill('SIGKILL');
  });
  return { child, stdout: () => stdout, stderr: () => stderr, exited };
}

async function started(r: Run): Promise<{ port: number; outbound: string }> {
  for (;;) {
    const m = READY.exec(r.stdout());
    if (m) return { port: Number(m[1]), outbound: m[2] };
    const code = await Promise.race([r.exited, new Promise<'wait'>((res) => setTimeout(() => res('wait'), 20))]);
    if (code !== 'wait') assert.fail(`exited ${code} before listening:\n${r.stdout()}\n${r.stderr()}`);
  }
}

async function stop(r: Run): Promise<void> {
  r.child.kill(process.platform === 'win32' ? 'SIGKILL' : 'SIGTERM');
  const code = await r.exited;
  if (process.platform !== 'win32') assert.equal(code, 0, 'SIGTERM exits 0');
}

let sites = 0;

interface Site {
  path: string;
  queueDir: string;
}

/** A site.toml with other tables as well as `[wa]`; `wa` replaces the default `[wa]` lines. */
async function writeSite(o: { core: FakeServer; gowa: FakeServer; queueDir?: string; wa?: string[] }): Promise<Site> {
  sites += 1;
  const tokenFile = join(root, `token-${sites}`);
  await fsp.writeFile(tokenFile, `${TOKEN}\n`);
  const queueDir = o.queueDir ?? join(root, `queue-${sites}`);
  const wa = o.wa ?? [
    `core_url = ${JSON.stringify(o.core.url)}`,
    `token_file = ${JSON.stringify(tokenFile)}`,
    `gowa_url = ${JSON.stringify(o.gowa.url)}`,
    `queue_dir = ${JSON.stringify(queueDir)}`,
  ];
  const text = [
    'role = "wa"',
    'site = "pc"',
    '',
    '[db]',
    'url = "postgresql://toolaah_app@toolaah-postgres:5432/toolaah"',
    'password_file = "/run/secrets/pg_app_password"',
    'mon_password_file = "/run/secrets/pg_mon_password"',
    'sync_mode = "vps"',
    '',
    '[limits]',
    'concurrency = 64',
    '',
    '[wa]',
    ...wa,
    '',
  ].join('\n');
  const path = join(root, `site-${sites}.toml`);
  await fsp.writeFile(path, text);
  return { path, queueDir };
}

const args = (site: Site): string[] => ['--config', site.path, '--host', '127.0.0.1', '--port', '0'];

function postWebhook(port: number, body: Record<string, unknown>): Promise<Response> {
  return fetch(`http://127.0.0.1:${port}/webhook`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify(body),
  });
}

const dmMessage = (id: string): Record<string, unknown> => ({ ...gowaGroupMessage(id), chat_id: DM_CHAT });

async function shadowIds(queueDir: string): Promise<string[]> {
  return (await fsp.readFile(join(queueDir, SHADOW_LOG), 'utf8')).split('\n').filter(Boolean);
}

const count = (text: string, needle: string): number => text.split(needle).length - 1;

function assertNoToken(r: Run): void {
  assert.ok(!r.stdout().includes(TOKEN), 'stdout has the token');
  assert.ok(!r.stderr().includes(TOKEN), 'stderr has the token');
}

test('prod (a): ready line, /healthz 200, 405 and 404 routes, no FakeClock in prod.js, no token in the output', async (t) => {
  const core = await fakeCore(t);
  const gowa = await fakeGowa(t);
  const r = run(t, args(await writeSite({ core, gowa })));
  const { port, outbound } = await started(r);
  assert.equal(outbound, 'shadow');
  assert.equal(count(r.stdout(), 'toolaah-wa-bridge listening on'), 1, 'one ready line');
  const health = await fetch(`http://127.0.0.1:${port}/healthz`);
  assert.equal(health.status, 200);
  assert.equal(await health.text(), '');
  const post = await fetch(`http://127.0.0.1:${port}/healthz`, { method: 'POST' });
  assert.equal(post.status, 405);
  assert.equal(post.headers.get('allow'), 'GET');
  await post.text();
  const clock = await fetch(`http://127.0.0.1:${port}/v1/test/clock`, { method: 'POST', body: '{}' });
  assert.equal(clock.status, 404);
  assert.deepEqual(await clock.json(), { error: 'not_found' });
  const prod = await fsp.readFile(join(out, 'prod.js'), 'utf8');
  assert.equal(count(prod, 'new FakeClock'), 0);
  assert.doesNotMatch(prod, /["'][^"'\n]*\bfake\/[^"'\n]*["']/, 'prod.js imports from fake/');
  await until(() => core.seen.some((s) => s.path === '/v1/wa/outbox'), 'the first outbox poll');
  assert.equal(core.seen[0].headers.authorization, `Bearer ${TOKEN}`);
  await stop(r);
  assertNoToken(r);
});

test('prod (b): sends off by default; group and DM inbound reach core, GOWA gets nothing, ids are logged, no ack', async (t) => {
  const core = await fakeCore(t);
  const gowa = await fakeGowa(t);
  const site = await writeSite({ core, gowa });
  const r = run(t, args(site));
  const { port, outbound } = await started(r);
  assert.equal(outbound, 'shadow');
  assert.equal((await postWebhook(port, gowaGroupMessage('CR209G1'))).status, 200);
  assert.equal((await postWebhook(port, dmMessage('CR209D1'))).status, 200);
  await until(() => inbounds(core).length === 2, 'both inbound POSTs');
  assert.deepEqual(
    inbounds(core)
      .map((s) => (JSON.parse(s.body.toString('utf8')) as { chat_jid: string }).chat_jid)
      .sort(),
    [DM_CHAT, GROUP_CHAT].sort(),
  );
  core.push([
    { id: 101, chat_jid: GROUP_CHAT, kind: 'reply', reply_to: 'CR209G1', text: 'Booked' },
    { id: 102, chat_jid: GROUP_CHAT, kind: 'react', reply_to: 'CR209G1', emoji: '✅' },
    { id: 103, chat_jid: DM_CHAT, kind: 'reply', reply_to: 'CR209D1', text: 'Booked' },
    { id: 104, chat_jid: DM_CHAT, kind: 'react', reply_to: 'CR209D1', emoji: '✅' },
  ]);
  await until(() => count(r.stdout(), '"event":"shadow_suppressed","what":"outbox"') === 4, 'four suppressed rows');
  await until(() => count(r.stdout(), '"what":"eyes"') === 2, 'both 👀 suppressed');
  await new Promise((res) => setTimeout(res, 200));
  assert.deepEqual(gowa.seen, [], 'GOWA got no request');
  assert.deepEqual(await shadowIds(site.queueDir), ['101', '102', '103', '104']);
  assert.deepEqual(core.acks(), [], 'no ack');
  await stop(r);
  assertNoToken(r);
});

test('prod (c): outbound_enabled = true sends the 👀 and the reply, and core gets the ack', async (t) => {
  const core = await fakeCore(t);
  const gowa = await fakeGowa(t);
  const base = await writeSite({ core, gowa });
  const lines = (await fsp.readFile(base.path, 'utf8')).trimEnd();
  await fsp.writeFile(base.path, `${lines}\noutbound_enabled = true\n`);
  const r = run(t, args(base));
  const { port, outbound } = await started(r);
  assert.equal(outbound, 'enabled');
  assert.equal((await postWebhook(port, gowaGroupMessage('CR209G2'))).status, 200);
  await until(() => inbounds(core).length === 1, 'the inbound POST');
  core.push([{ id: 201, chat_jid: GROUP_CHAT, kind: 'reply', reply_to: 'CR209G2', text: 'Booked' }]);
  await until(() => core.acks().length === 1, 'the ack');
  await until(() => gowa.seen.length === 2, 'two GOWA sends');
  const paths = gowa.seen.map((s) => s.path).sort();
  assert.deepEqual(paths, ['/message/CR209G2/reaction', '/send/message']);
  const react = gowa.seen.find((s) => s.path.endsWith('/reaction'));
  assert.deepEqual(JSON.parse(react?.body.toString('utf8') ?? '{}'), { phone: GROUP_CHAT, emoji: '👀' });
  const sent = gowa.seen.find((s) => s.path === '/send/message');
  assert.equal((JSON.parse(sent?.body.toString('utf8') ?? '{}') as { message: string }).message, 'Booked');
  assert.deepEqual(core.acks(), ['/v1/wa/outbox/201/ack']);
  assert.deepEqual(await shadowIds(base.queueDir), []);
  await stop(r);
  assertNoToken(r);
});

test('prod: outbound_enabled = "true" (a string) stays in shadow mode', async (t) => {
  const core = await fakeCore(t);
  const gowa = await fakeGowa(t);
  const base = await writeSite({ core, gowa });
  const lines = (await fsp.readFile(base.path, 'utf8')).trimEnd();
  await fsp.writeFile(base.path, `${lines}\noutbound_enabled = "true"\n`);
  const r = run(t, args(base));
  assert.equal((await started(r)).outbound, 'shadow');
  core.push([{ id: 401, chat_jid: GROUP_CHAT, kind: 'reply', reply_to: null, text: 'hello' }]);
  await until(() => r.stdout().includes('"outbox_id":401'), 'row 401 suppressed');
  assert.deepEqual(gowa.seen, []);
  await stop(r);
});

test('prod (e): rows suppressed in shadow mode are never sent after a restart with sends on; a new row is', async (t) => {
  const core = await fakeCore(t);
  const gowa = await fakeGowa(t);
  const shadowSite = await writeSite({ core, gowa });
  const old = [
    { id: 301, chat_jid: GROUP_CHAT, kind: 'reply', reply_to: null, text: 'old group' },
    { id: 302, chat_jid: DM_CHAT, kind: 'reply', reply_to: null, text: 'old dm' },
  ];
  const r1 = run(t, args(shadowSite));
  await started(r1);
  core.push(old);
  await until(() => count(r1.stdout(), '"what":"outbox"') === 2, 'two suppressed rows');
  await stop(r1);
  assert.deepEqual(await shadowIds(shadowSite.queueDir), ['301', '302']);

  const lines = (await fsp.readFile(shadowSite.path, 'utf8')).trimEnd();
  await fsp.writeFile(shadowSite.path, `${lines}\noutbound_enabled = true\n`);
  const r2 = run(t, args(shadowSite));
  assert.equal((await started(r2)).outbound, 'enabled');
  core.push([...old, { id: 303, chat_jid: GROUP_CHAT, kind: 'reply', reply_to: null, text: 'new' }]);
  await until(() => core.acks().length === 1, 'the ack of the new row');
  await new Promise((res) => setTimeout(res, 200));
  assert.equal(gowa.seen.length, 1, 'one GOWA request');
  assert.equal(gowa.seen[0].path, '/send/message');
  assert.equal((JSON.parse(gowa.seen[0].body.toString('utf8')) as { message: string }).message, 'new');
  assert.deepEqual(core.acks(), ['/v1/wa/outbox/303/ack']);
  assert.match(r2.stdout(), /"event":"shadow_skipped","outbox_id":301,"kind":"reply"/);
  assert.match(r2.stdout(), /"event":"shadow_skipped","outbox_id":302,"kind":"reply"/);
  assert.deepEqual(await shadowIds(shadowSite.queueDir), ['301', '302']);
  await stop(r2);
});

test('prod: no --config exits 2 with a toolaah-wa-bridge: line and no listener', async (t) => {
  const r = run(t, ['--host', '127.0.0.1', '--port', '0']);
  assert.equal(await r.exited, 2);
  assert.equal(r.stderr(), 'toolaah-wa-bridge: --config is required\n');
  assert.doesNotMatch(r.stdout(), /listening on/);
});

for (const [name, edit, want] of [
  ['a [wa] with no core_url', (wa: string[]) => wa.filter((l) => !l.startsWith('core_url')), 'config: wa.core_url required'],
  ['a [wa] with an extra key', (wa: string[]) => [...wa, `token = ${JSON.stringify(TOKEN)}`], 'config: wa.token unknown_key'],
] as const) {
  test(`prod: ${name} exits 2 with a config: line, no listener, no core call and no value on stderr`, async (t) => {
    const core = await fakeCore(t);
    const gowa = await fakeGowa(t);
    const full = await writeSite({ core, gowa });
    const wa = (await fsp.readFile(full.path, 'utf8')).split('[wa]\n')[1].split('\n').filter(Boolean);
    const site = await writeSite({ core, gowa, wa: edit(wa) });
    const r = run(t, args(site));
    assert.equal(await r.exited, 2);
    assert.equal(r.stderr(), `toolaah-wa-bridge: ${want}\n`);
    assert.doesNotMatch(r.stdout(), /listening on/);
    for (const value of [TOKEN, core.url, gowa.url, site.queueDir]) {
      assert.ok(!r.stderr().includes(value) && !r.stdout().includes(value), `output has ${value}`);
    }
    assert.equal(core.seen.length, 0);
    assert.equal(gowa.seen.length, 0);
  });
}
