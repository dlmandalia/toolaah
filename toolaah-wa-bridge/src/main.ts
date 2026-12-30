/**
 * Test-image entry point (CR-126, D-606; CR-154, D-634): `node dist/main.js --role test
 * [--host <addr>] [--port <n>] [--queue-dir <path>] [--core-url <url> --token-file <path>
 * --gowa-url <url>]`. Without the three live flags it starts only the CR-123 test listener with a
 * `FakeClock` and a real queue-writable probe. With all three it starts the src/serve runtime
 * (`POST /webhook` and `startLive`) on the same `FakeClock`, with the test routes as its
 * fallback. Config by flags only (ADR-014). `build:prod` deletes the compiled file, so only the
 * test image has it. See src/fake/README.md and src/serve/README.md.
 *
 * Imports use `.js` specifiers, not the `.ts` specifiers (with TS5097 suppressed) used elsewhere:
 * `tsc` emits specifiers unchanged and `dist/` is what runs, so `.ts` ones would not load there.
 * The runtime is loaded only after `registerTsSpecifierHook()`, because the units it imports use
 * `.ts` specifiers (Defect 1 in evidence/CR-154/defects.md).
 */
import { constants } from 'node:fs';
import { access } from 'node:fs/promises';

import { FakeClock, SystemClock } from './clock.js';
import {
  TestListenerRoleError,
  createTestRoutes,
  startTestListener,
  type TestListener,
} from './fake/test_listener.js';
import { registerTsSpecifierHook } from './serve/ts_specifier_hook.js';

interface Options {
  role: string;
  host: string;
  port: number;
  queueDir: string;
  coreUrl?: string;
  tokenFile?: string;
  gowaUrl?: string;
}

const FLAGS = ['--role', '--host', '--port', '--queue-dir', '--core-url', '--token-file', '--gowa-url'];

function fail(message: string): never {
  process.stderr.write(`toolaah-wa-bridge: ${message}\n`);
  process.exit(2);
}

function parseArgs(argv: string[]): Options {
  let role: string | undefined;
  const opts: Omit<Options, 'role'> = { host: '0.0.0.0', port: 8080, queueDir: '/var/lib/toolaah/waqueue' };
  for (let i = 0; i < argv.length; i += 1) {
    const flag = argv[i];
    if (!FLAGS.includes(flag)) fail(`unknown argument ${flag}`);
    const value = argv[i + 1];
    if (value === undefined) fail(`${flag} needs a value`);
    i += 1;
    if (flag === '--role') role = value;
    else if (flag === '--host') opts.host = value;
    else if (flag === '--queue-dir') opts.queueDir = value;
    else if (flag === '--core-url') opts.coreUrl = value;
    else if (flag === '--token-file') opts.tokenFile = value;
    else if (flag === '--gowa-url') opts.gowaUrl = value;
    else {
      if (!/^\d+$/.test(value) || Number(value) > 65535) fail(`--port must be 0-65535, got ${value}`);
      opts.port = Number(value);
    }
  }
  if (role === undefined) fail('--role is required');
  const live = [opts.coreUrl, opts.tokenFile, opts.gowaUrl].filter((v) => v !== undefined).length;
  if (live !== 0 && live !== 3) fail('--core-url, --token-file and --gowa-url go together');
  return { role, ...opts };
}

const opts = parseArgs(process.argv.slice(2));
const clock = new FakeClock(new SystemClock().nowUtcMs());
const queueWritable = (): Promise<boolean> =>
  access(opts.queueDir, constants.W_OK).then(
    () => true,
    () => false,
  );

function roleFailed(e: unknown): never {
  if (e instanceof TestListenerRoleError) fail(e.message);
  throw e;
}

let server: { address: { host: string; port: number }; close(): Promise<void> };
if (opts.coreUrl !== undefined && opts.tokenFile !== undefined && opts.gowaUrl !== undefined) {
  let fallback: ReturnType<typeof createTestRoutes>;
  try {
    fallback = createTestRoutes({ role: opts.role, clock, queueWritable });
  } catch (e) {
    roleFailed(e);
  }
  registerTsSpecifierHook();
  const { startServe } = await import('./serve/index.js');
  const started = await startServe({
    host: opts.host,
    port: opts.port,
    queueDir: opts.queueDir,
    coreUrl: opts.coreUrl,
    tokenFile: opts.tokenFile,
    gowaUrl: opts.gowaUrl,
    // The test image sends to the GOWA stub only.
    outboundEnabled: true,
    clock,
    fallback,
    log: (line) => process.stdout.write(`${line}\n`),
  });
  if (!started.ok) {
    const { error } = started;
    const detail = 'code' in error ? ` ${error.code}` : 'key' in error ? ` ${error.key}` : '';
    fail(`start failed: ${error.kind}${detail}`);
  }
  server = started.value;
} else {
  let listener: TestListener;
  try {
    listener = await startTestListener({ role: opts.role, clock, queueWritable, host: opts.host, port: opts.port });
  } catch (e) {
    roleFailed(e);
  }
  server = listener;
}
const { address, close } = server;
process.stdout.write(`toolaah-wa-bridge test listener on ${address.host}:${address.port}\n`);
for (const sig of ['SIGINT', 'SIGTERM'] as const) process.on(sig, () => close().then(() => process.exit(0)));
