/**
 * Production entry point (CR-209; closes #798): `node dist/prod.js --config <site.toml>
 * [--host <addr>] [--port <n>]`. Config comes from the `[wa]` table of `site.toml` only
 * (src/prod_config.ts); no environment variable is read (ADR-014). Start order: flags, config,
 * transport guard, then the src/serve runtime (`POST /webhook` and `startLive`) on a
 * `SystemClock`, with a production fallback for `GET /healthz`. WhatsApp sends are off (shadow
 * mode) unless `outbound_enabled = true` (FR-41; src/live/index.ts module doc). Every start-up
 * failure prints one `toolaah-wa-bridge: …` line on stderr and exits 2 before a socket is open.
 * The token is read by `startLive` and never printed. See src/serve/README.md.
 *
 * Imports use `.js` specifiers, and the runtime is loaded only after `registerTsSpecifierHook()`,
 * as in main.ts. Nothing is imported from src/fake/, which `build:prod` deletes.
 */
import { constants } from 'node:fs';
import { access, readFile } from 'node:fs/promises';
import type { IncomingMessage, ServerResponse } from 'node:http';

import { SystemClock } from './clock.js';
import { prodConfig } from './prod_config.js';
import { registerTsSpecifierHook } from './serve/ts_specifier_hook.js';
import { checkTransport } from './transport_guard/index.js';

const HEALTH_PATH = '/healthz';
const FLAGS = ['--config', '--host', '--port'];

function fail(message: string): never {
  process.stderr.write(`toolaah-wa-bridge: ${message}\n`);
  process.exit(2);
}

function errCode(e: unknown): string {
  const code = (e as { code?: unknown }).code;
  return typeof code === 'string' ? code : 'UNKNOWN';
}

function parseArgs(argv: string[]): { config: string; host: string; port: number } {
  let config: string | undefined;
  let host = '0.0.0.0';
  let port = 8080;
  for (let i = 0; i < argv.length; i += 1) {
    const flag = argv[i];
    if (!FLAGS.includes(flag)) fail(`unknown argument ${flag}`);
    const value = argv[i + 1];
    if (value === undefined) fail(`${flag} needs a value`);
    i += 1;
    if (flag === '--config') config = value;
    else if (flag === '--host') host = value;
    else {
      if (!/^\d+$/.test(value) || Number(value) > 65535) fail(`--port must be 0-65535, got ${value}`);
      port = Number(value);
    }
  }
  if (config === undefined) fail('--config is required');
  return { config, host, port };
}

function send(res: ServerResponse, status: number, error?: string, headers: Record<string, string> = {}): void {
  res.statusCode = status;
  for (const [k, v] of Object.entries(headers)) res.setHeader(k, v);
  if (error === undefined) {
    res.end();
    return;
  }
  res.setHeader('content-type', 'application/json');
  res.end(JSON.stringify({ error }));
}

const opts = parseArgs(process.argv.slice(2));

let text: string;
try {
  text = await readFile(opts.config, 'utf8');
} catch (e) {
  fail(`config: unreadable ${errCode(e)}`);
}
const parsed = prodConfig(text);
if (!parsed.ok) {
  const { error } = parsed;
  fail(error.kind === 'invalid_toml' ? 'config: invalid TOML' : `config: ${error.key} ${error.rule}`);
}
const wa = parsed.value;

const guard = checkTransport({ production: true, transport: 'gowa' });
if (!guard.ok) fail(`transport refused: ${guard.error}`);

const clock = new SystemClock();

async function fallback(req: IncomingMessage, res: ServerResponse): Promise<void> {
  const path = new URL(req.url ?? '/', 'http://localhost').pathname;
  if (path !== HEALTH_PATH) {
    send(res, 404, 'not_found');
    return;
  }
  if (req.method !== 'GET') {
    send(res, 405, 'method_not_allowed', { allow: 'GET' });
    return;
  }
  const writable = await access(wa.queueDir, constants.W_OK).then(
    () => true,
    () => false,
  );
  if (writable) send(res, 200);
  else send(res, 503, 'queue_not_writable');
}

registerTsSpecifierHook();
const { startServe } = await import('./serve/index.js');
const started = await startServe({
  host: opts.host,
  port: opts.port,
  queueDir: wa.queueDir,
  coreUrl: wa.coreUrl,
  tokenFile: wa.tokenFile,
  gowaUrl: wa.gowaUrl,
  outboundEnabled: wa.outboundEnabled,
  clock,
  fallback,
  log: (line) => process.stdout.write(`${line}\n`),
});
if (!started.ok) {
  const { error } = started;
  const detail = 'code' in error ? ` ${error.code}` : 'key' in error ? ` ${error.key}` : '';
  fail(`start failed: ${error.kind}${detail}`);
}
const { address, close } = started.value;
const outbound = wa.outboundEnabled ? 'enabled' : 'shadow';
process.stdout.write(`toolaah-wa-bridge listening on ${address.host}:${address.port} outbound=${outbound}\n`);
for (const sig of ['SIGINT', 'SIGTERM'] as const) process.on(sig, () => close().then(() => process.exit(0)));
