/**
 * Test-image entry point (CR-126, D-606): `node dist/main.js --role test [--host <addr>]
 * [--port <n>] [--queue-dir <path>]` starts the CR-123 test listener with a `FakeClock` and a
 * real queue-writable probe. Config by flags only (ADR-014). `build:prod` deletes the compiled
 * file, so only the test image has it. See src/fake/README.md.
 *
 * Imports use `.js` specifiers, not the `.ts` specifiers (with TS5097 suppressed) used elsewhere:
 * `tsc` emits specifiers unchanged and `dist/` is what runs, so `.ts` ones would not load there.
 */
import { constants } from 'node:fs';
import { access } from 'node:fs/promises';

import { FakeClock, SystemClock } from './clock.js';
import { TestListenerRoleError, startTestListener, type TestListener } from './fake/test_listener.js';

interface Options {
  role: string;
  host: string;
  port: number;
  queueDir: string;
}

function fail(message: string): never {
  process.stderr.write(`toolaah-wa-bridge: ${message}\n`);
  process.exit(2);
}

function parseArgs(argv: string[]): Options {
  let role: string | undefined;
  const opts = { host: '0.0.0.0', port: 8080, queueDir: '/var/lib/toolaah/waqueue' };
  for (let i = 0; i < argv.length; i += 1) {
    const flag = argv[i];
    if (flag !== '--role' && flag !== '--host' && flag !== '--port' && flag !== '--queue-dir') {
      fail(`unknown argument ${flag}`);
    }
    const value = argv[i + 1];
    if (value === undefined) fail(`${flag} needs a value`);
    i += 1;
    if (flag === '--role') role = value;
    else if (flag === '--host') opts.host = value;
    else if (flag === '--queue-dir') opts.queueDir = value;
    else {
      if (!/^\d+$/.test(value) || Number(value) > 65535) fail(`--port must be 0-65535, got ${value}`);
      opts.port = Number(value);
    }
  }
  if (role === undefined) fail('--role is required');
  return { role, ...opts };
}

const opts = parseArgs(process.argv.slice(2));
const clock = new FakeClock(new SystemClock().nowUtcMs());
const queueWritable = (): Promise<boolean> =>
  access(opts.queueDir, constants.W_OK).then(
    () => true,
    () => false,
  );

let listener: TestListener;
try {
  listener = await startTestListener({ role: opts.role, clock, queueWritable, host: opts.host, port: opts.port });
} catch (e) {
  if (e instanceof TestListenerRoleError) fail(e.message);
  throw e;
}
const { address, close } = listener;
process.stdout.write(`toolaah-wa-bridge test listener on ${address.host}:${address.port}\n`);
for (const sig of ['SIGINT', 'SIGTERM'] as const) process.on(sig, () => close().then(() => process.exit(0)));
