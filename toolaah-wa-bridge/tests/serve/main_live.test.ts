// CR-154 (D-634): the compiled entry point with the live flags. The package is compiled into a temp
// outDir, as test/fake/main.test.ts does, so the run also proves the resolve hook loads the units'
// `.ts` specifiers from compiled output.
import assert from 'node:assert/strict';
import { spawn, spawnSync, type ChildProcess } from 'node:child_process';
import * as fsp from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, before, test } from 'node:test';
import { fileURLToPath } from 'node:url';

import { fakeCore, gowaGroupMessage, inbounds, reply, until, type FakeServer } from './helpers.ts';

const PKG = fileURLToPath(new URL('../..', import.meta.url));
const TSC = join(PKG, 'node_modules', 'typescript', 'bin', 'tsc');
const LISTENING = /^toolaah-wa-bridge test listener on 127\.0\.0\.1:(\d+)$/m;
const TOKEN = 'tok-CR154-main-dummy';
const MARKER = 'CR154-LEAK-MARKER-7f3a9c2e1b';

let out = '';
let root = '';

before(async () => {
  out = await fsp.mkdtemp(join(tmpdir(), 'wa-bridge-main-live-'));
  const r = spawnSync(process.execPath, [TSC, '-p', 'tsconfig.json', '--outDir', out], {
    cwd: PKG,
    encoding: 'utf8',
  });
  assert.equal(r.status, 0, `tsc failed:\n${r.stdout}\n${r.stderr}`);
  await fsp.writeFile(join(out, 'package.json'), '{"type":"module"}\n');
  root = await fsp.mkdtemp(join(tmpdir(), 'wa-bridge-main-live-run-'));
});

after(async () => {
  await fsp.rm(out, { recursive: true, force: true });
  await fsp.rm(root, { recursive: true, force: true });
});

type Ctx = { after(fn: () => Promise<void> | void): void };

interface Run {
  child: ChildProcess;
  stdout: () => string;
  stderr: () => string;
  exited: Promise<number | null>;
}

function run(t: Ctx, args: string[]): Run {
  const child = spawn(process.execPath, [join(out, 'main.js'), ...args], { stdio: ['ignore', 'pipe', 'pipe'] });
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

async function started(r: Run): Promise<number> {
  for (;;) {
    const m = LISTENING.exec(r.stdout());
    if (m) return Number(m[1]);
    const code = await Promise.race([r.exited, new Promise<'wait'>((res) => setTimeout(() => res('wait'), 20))]);
    if (code !== 'wait') assert.fail(`exited ${code} before listening:\n${r.stdout()}\n${r.stderr()}`);
  }
}

let n = 0;
async function liveArgs(core: FakeServer, token: string): Promise<string[]> {
  n += 1;
  const tokenFile = join(root, `token-${n}`);
  await fsp.writeFile(tokenFile, `${token}\n`);
  return [
    '--role',
    'test',
    '--host',
    '127.0.0.1',
    '--port',
    '0',
    '--queue-dir',
    join(root, `queue-${n}`),
    '--core-url',
    core.url,
    '--token-file',
    tokenFile,
    '--gowa-url',
    'http://127.0.0.1:9',
  ];
}

function postWebhook(port: number, id: string): Promise<Response> {
  return fetch(`http://127.0.0.1:${port}/webhook`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify(gowaGroupMessage(id)),
  });
}

test('7f: compiled main with the live flags serves /healthz, the clock route and /webhook; core gets the bearer', async (t) => {
  const core = await fakeCore();
  t.after(() => core.close());
  const r = run(t, await liveArgs(core, TOKEN));
  const port = await started(r);
  const health = await fetch(`http://127.0.0.1:${port}/healthz`);
  assert.equal(health.status, 200);
  await health.text();
  const clock = await fetch(`http://127.0.0.1:${port}/v1/test/clock`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ advance_ms: 0 }),
  });
  assert.equal(clock.status, 204);
  await clock.text();
  const hook = await postWebhook(port, 'CR154M1');
  assert.equal(hook.status, 200);
  assert.deepEqual(await hook.json(), { msg_id: 'CR154M1', state: 'QUEUED' });
  await until(() => inbounds(core).length === 1, 'the inbound POST');
  assert.equal(inbounds(core)[0].headers.authorization, `Bearer ${TOKEN}`);
  assert.equal(inbounds(core)[0].headers['idempotency-key'], 'CR154M1');
  if (process.platform !== 'win32') {
    r.child.kill('SIGTERM');
    assert.equal(await r.exited, 0);
  }
});

test('7g: with core answering 401 and 500 the token never appears in stdout or stderr', async (t) => {
  const core = await fakeCore({
    inbound: (_, res) => reply(res, 401, { code: 'UNAUTHORIZED', code_num: 401 }),
    outbox: (_, res) => reply(res, 500, { code: 'INTERNAL', code_num: 500 }),
  });
  t.after(() => core.close());
  const r = run(t, await liveArgs(core, MARKER));
  const port = await started(r);
  const hook = await postWebhook(port, 'CR154M2');
  assert.equal(hook.status, 200);
  await hook.text();
  await until(() => r.stdout().includes('"event":"inbound_failed"'), 'the inbound_failed log line');
  await until(() => r.stdout().includes('"event":"outbox_poll_failed"'), 'the outbox_poll_failed log line');
  assert.match(r.stdout(), /"msg_id":"CR154M2".*"status":401/);
  r.child.kill(process.platform === 'win32' ? 'SIGKILL' : 'SIGTERM');
  await r.exited;
  assert.equal(inbounds(core)[0].headers.authorization, `Bearer ${MARKER}`);
  assert.ok(!r.stdout().includes(MARKER), 'stdout has the token');
  assert.ok(!r.stderr().includes(MARKER), 'stderr has the token');
});

for (const [name, drop] of [
  ['only --core-url', ['--token-file', '--gowa-url']],
  ['no --gowa-url', ['--gowa-url']],
] as const) {
  test(`7h: ${name} exits 2 with a toolaah-wa-bridge: stderr line and no listener`, async (t) => {
    const core = await fakeCore();
    t.after(() => core.close());
    const args = await liveArgs(core, TOKEN);
    for (const flag of drop) args.splice(args.indexOf(flag), 2);
    const r = run(t, args);
    assert.equal(await r.exited, 2);
    assert.match(r.stderr(), /^toolaah-wa-bridge: --core-url, --token-file and --gowa-url go together$/m);
    assert.doesNotMatch(r.stdout(), /listener on/);
  });
}

test('7h: a missing token file exits 2 with token_file_unreadable and no token text', async (t) => {
  const core = await fakeCore();
  t.after(() => core.close());
  const args = await liveArgs(core, MARKER);
  args[args.indexOf('--token-file') + 1] = join(root, 'no-such-token');
  const r = run(t, args);
  assert.equal(await r.exited, 2);
  assert.equal(r.stderr(), 'toolaah-wa-bridge: start failed: token_file_unreadable ENOENT\n');
  assert.doesNotMatch(r.stdout(), /listener on/);
  assert.ok(!r.stdout().includes(MARKER) && !r.stderr().includes(MARKER));
  assert.equal(core.seen.length, 0);
});

test('7h: --role primary with the live flags exits 2 before starting', async (t) => {
  const core = await fakeCore();
  t.after(() => core.close());
  const args = await liveArgs(core, TOKEN);
  args[args.indexOf('--role') + 1] = 'primary';
  const r = run(t, args);
  assert.equal(await r.exited, 2);
  assert.match(r.stderr(), /^toolaah-wa-bridge: test listener starts only for role "test"/m);
  assert.doesNotMatch(r.stdout(), /listener on/);
  assert.equal(core.seen.length, 0);
});
