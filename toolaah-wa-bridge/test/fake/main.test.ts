// CR-126 (D-606): the compiled entry point dist/main.js starts the test listener only for
// `--role test`. The package is compiled into a temp outDir, not dist/, because
// prod_build.test.ts uses dist/ and `node --test` runs files in parallel.
import assert from 'node:assert/strict';
import { spawn, spawnSync, type ChildProcess } from 'node:child_process';
import * as fsp from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, before, test } from 'node:test';
import { fileURLToPath } from 'node:url';

const PKG = fileURLToPath(new URL('../..', import.meta.url));
const TSC = join(PKG, 'node_modules', 'typescript', 'bin', 'tsc');
const LISTENING = /^toolaah-wa-bridge test listener on 127\.0\.0\.1:(\d+)$/m;

let out = '';
let queueDir = '';

before(async () => {
  out = await fsp.mkdtemp(join(tmpdir(), 'wa-bridge-main-'));
  const r = spawnSync(process.execPath, [TSC, '-p', 'tsconfig.json', '--outDir', out], {
    cwd: PKG,
    encoding: 'utf8',
  });
  assert.equal(r.status, 0, `tsc failed:\n${r.stdout}\n${r.stderr}`);
  // The temp dir is outside the package, so mark the output as ES modules like package.json does.
  await fsp.writeFile(join(out, 'package.json'), '{"type":"module"}\n');
  queueDir = await fsp.mkdtemp(join(tmpdir(), 'wa-bridge-queue-'));
});

after(async () => {
  await fsp.rm(out, { recursive: true, force: true });
  await fsp.rm(queueDir, { recursive: true, force: true });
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

/** Waits for the listening line and returns the bound port; fails if the child exits first. */
async function started(r: Run): Promise<number> {
  for (;;) {
    const m = LISTENING.exec(r.stdout());
    if (m) return Number(m[1]);
    const code = await Promise.race([r.exited, new Promise<'wait'>((res) => setTimeout(() => res('wait'), 20))]);
    if (code !== 'wait') assert.fail(`exited ${code} before listening:\n${r.stdout()}\n${r.stderr()}`);
  }
}

const listenArgs = (dir: string): string[] => ['--role', 'test', '--host', '127.0.0.1', '--port', '0', '--queue-dir', dir];

function postClock(port: number, body: unknown): Promise<Response> {
  return fetch(`http://127.0.0.1:${port}/v1/test/clock`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify(body),
  });
}

test('main --role test: listening line, /healthz 200, clock set and advance 204', async (t) => {
  const r = run(t, listenArgs(queueDir));
  const port = await started(r);
  const health = await fetch(`http://127.0.0.1:${port}/healthz`);
  assert.equal(health.status, 200);
  await health.text();
  const set = await postClock(port, { set: '2026-11-27T04:30:00Z' });
  assert.equal(set.status, 204);
  await set.text();
  const adv = await postClock(port, { advance_ms: 1000 });
  assert.equal(adv.status, 204);
  await adv.text();
});

test('main --role test with a missing queue dir: /healthz 503 queue_not_writable', async (t) => {
  const r = run(t, listenArgs(join(queueDir, 'does-not-exist')));
  const port = await started(r);
  const health = await fetch(`http://127.0.0.1:${port}/healthz`);
  assert.equal(health.status, 503);
  assert.deepEqual(await health.json(), { error: 'queue_not_writable' });
});

for (const [name, args] of [
  ['--role primary', ['--role', 'primary', '--host', '127.0.0.1', '--port', '0']],
  ['no --role', ['--host', '127.0.0.1', '--port', '0']],
] as const) {
  test(`main ${name}: exits 2 with a toolaah-wa-bridge: stderr line and no listener`, async (t) => {
    const r = run(t, [...args]);
    assert.equal(await r.exited, 2);
    assert.match(r.stderr(), /^toolaah-wa-bridge: /m);
    assert.doesNotMatch(r.stdout(), /listener on/);
  });
}

test('main exits 0 on SIGTERM after a successful start', { skip: process.platform === 'win32' }, async (t) => {
  const r = run(t, listenArgs(queueDir));
  await started(r);
  r.child.kill('SIGTERM');
  assert.equal(await r.exited, 0);
});
