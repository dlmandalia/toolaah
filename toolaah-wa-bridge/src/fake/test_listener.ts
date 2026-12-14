/**
 * Test-build HTTP listener (CR-123, 03-hld-test.md §2 and §4). Serves `GET /healthz` and
 * `POST /v1/test/clock` against a `FakeClock`, and starts only for role `test`.
 * `build:prod` deletes `dist/fake`, and nothing outside `src/fake/` imports this file, so the
 * prod build never contains it. See README.md for the body and status contract.
 */
import { createServer } from 'node:http';
import type { IncomingMessage, Server, ServerResponse } from 'node:http';
import type { AddressInfo } from 'node:net';
import type { FakeClock } from '../clock.ts';

export const TEST_CLOCK_PATH = '/v1/test/clock';
export const HEALTH_PATH = '/healthz';
/** Largest `POST /v1/test/clock` body read; valid bodies are under 100 bytes. */
export const MAX_CLOCK_BODY_BYTES = 4096;

const RFC3339_UTC = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d{1,9})?Z$/;

export class TestListenerRoleError extends Error {
  readonly code = 'ROLE_NOT_TEST';

  constructor(role: string) {
    super(`test listener starts only for role "test", not ${JSON.stringify(role)}`);
    this.name = 'TestListenerRoleError';
  }
}

export interface TestListener {
  /** The bound address; `port` is the real port when 0 was asked for. */
  address: { host: string; port: number };
  close(): Promise<void>;
}

export interface TestListenerOptions {
  role: string;
  clock: FakeClock;
  queueWritable: () => boolean | Promise<boolean>;
  host: string;
  port: number;
}

type ClockOp = { kind: 'set'; wallMs: number } | { kind: 'advance'; ms: number };
type Parsed = { ok: true; op: ClockOp } | { ok: false; reason: string };

const bad = (reason: string): Parsed => ({ ok: false, reason });

/** A `set` value as epoch ms, or null when it is not RFC 3339 UTC (`Z`) or not a real instant. */
function parseSet(v: string): number | null {
  if (!RFC3339_UTC.test(v)) return null;
  const ms = Date.parse(v);
  if (!Number.isFinite(ms)) return null;
  // Date.parse rolls impossible dates over (02-30 -> 03-02); the round trip catches that.
  if (new Date(ms).toISOString().slice(0, 19) !== v.slice(0, 19)) return null;
  return ms;
}

/** Validates a clock body: a plain object with exactly one of `set` or `advance_ms`. */
function parseClockBody(bytes: Uint8Array): Parsed {
  let v: unknown;
  try {
    v = JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(bytes));
  } catch {
    return bad('invalid_json');
  }
  if (typeof v !== 'object' || v === null || Array.isArray(v)) return bad('not_an_object');
  const keys = Object.keys(v);
  if (keys.length !== 1) return bad('want_exactly_one_key');
  const o = v as Record<string, unknown>;
  if (keys[0] === 'set') {
    if (typeof o.set !== 'string') return bad('invalid_set');
    const wallMs = parseSet(o.set);
    return wallMs === null ? bad('invalid_set') : { ok: true, op: { kind: 'set', wallMs } };
  }
  if (keys[0] === 'advance_ms') {
    const ms = o.advance_ms;
    if (typeof ms !== 'number' || !Number.isSafeInteger(ms) || ms < 0) return bad('invalid_advance_ms');
    return { ok: true, op: { kind: 'advance', ms } };
  }
  return bad('unknown_key');
}

function send(res: ServerResponse, status: number, error?: string, headers: Record<string, string> = {}): void {
  if (res.headersSent) return;
  res.statusCode = status;
  for (const [k, v] of Object.entries(headers)) res.setHeader(k, v);
  if (error === undefined) {
    res.end();
    return;
  }
  res.setHeader('content-type', 'application/json');
  res.end(JSON.stringify({ error }));
}

/** Reads the whole body; null when it is over the cap (the rest is drained, not kept). */
function readBody(req: IncomingMessage): Promise<Uint8Array | null> {
  return new Promise((resolve, reject) => {
    const chunks: Uint8Array[] = [];
    let received = 0;
    req.on('data', (chunk: Uint8Array) => {
      received += chunk.length;
      if (received > MAX_CLOCK_BODY_BYTES) {
        chunks.length = 0;
      } else {
        chunks.push(chunk);
      }
    });
    req.on('end', () => resolve(received > MAX_CLOCK_BODY_BYTES ? null : Buffer.concat(chunks)));
    req.on('error', reject);
  });
}

export type TestRoutesOptions = Pick<TestListenerOptions, 'role' | 'clock' | 'queueWritable'>;

/**
 * The listener's routes as one request handler, so the CR-154 runtime can put `POST /webhook` in
 * front of them. Throws `TestListenerRoleError` unless role is `test`.
 */
export function createTestRoutes(opts: TestRoutesOptions): (req: IncomingMessage, res: ServerResponse) => Promise<void> {
  if (opts.role !== 'test') throw new TestListenerRoleError(opts.role);
  const { clock, queueWritable } = opts;
  // Clock requests run one at a time, in arrival order, so advances never interleave.
  let tail: Promise<unknown> = Promise.resolve();

  function serial<T>(fn: () => Promise<T>): Promise<T> {
    const run = tail.then(fn, fn);
    tail = run.catch(() => undefined);
    return run;
  }

  async function health(res: ServerResponse): Promise<void> {
    let writable = false;
    try {
      writable = (await queueWritable()) === true;
    } catch {
      writable = false;
    }
    if (writable) send(res, 200);
    else send(res, 503, 'queue_not_writable');
  }

  async function setClock(req: IncomingMessage, res: ServerResponse): Promise<void> {
    const body = await readBody(req);
    if (body === null) {
      send(res, 400, 'body_too_large');
      return;
    }
    const parsed = parseClockBody(body);
    if (!parsed.ok) {
      send(res, 400, parsed.reason);
      return;
    }
    const { op } = parsed;
    await serial(async () => {
      if (op.kind === 'set') clock.set(op.wallMs);
      else await clock.advance(op.ms);
    });
    send(res, 204);
  }

  async function route(req: IncomingMessage, res: ServerResponse): Promise<void> {
    const path = new URL(req.url ?? '/', 'http://localhost').pathname;
    if (path === HEALTH_PATH) {
      if (req.method === 'GET') await health(res);
      else send(res, 405, 'method_not_allowed', { allow: 'GET' });
    } else if (path === TEST_CLOCK_PATH) {
      if (req.method === 'POST') await setClock(req, res);
      else send(res, 405, 'method_not_allowed', { allow: 'POST' });
    } else {
      send(res, 404, 'not_found');
    }
  }

  return route;
}

/** Starts the listener. Rejects with `TestListenerRoleError`, before any socket, unless role is `test`. */
export async function startTestListener(opts: TestListenerOptions): Promise<TestListener> {
  const route = createTestRoutes(opts);
  const server: Server = createServer((req, res) => {
    route(req, res).catch(() => send(res, 500, 'internal'));
  });
  await new Promise<void>((resolve, reject) => {
    server.once('error', reject);
    server.listen(opts.port, opts.host, () => {
      server.off('error', reject);
      resolve();
    });
  });
  const bound = server.address() as AddressInfo;

  return {
    address: { host: bound.address, port: bound.port },
    close: () =>
      new Promise<void>((resolve, reject) => {
        server.close((e) => (e === undefined ? resolve() : reject(e)));
        server.closeAllConnections();
      }),
  };
}
