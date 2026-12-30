/**
 * Bridge runtime (CR-154, D-634; 04-lld/02-w2-wiring.md §4). One node:http server: `POST /webhook`
 * goes through `createWebhookHandler` over the fsynced queue in `queueDir`, and every other path
 * goes to the caller's `fallback`. `startLive` runs the inbound, holding and outbox loops against
 * core, with `createGowaHttpSender` as the GOWA side and `queueDir` as its `stateDir`.
 *
 * Start order: open the queue, start live (reads the token file), build the webhook handler,
 * listen. The handler downloads file messages from `gowaUrl` only, into `<queueDir>/media/`
 * (CR-177; webhook_queue module doc), and live uploads them to core before the inbound. Config comes from the caller only; no environment variable is read. The token is read by
 * `startLive` and is never held, returned or logged here. See README.md.
 */
import { createServer } from 'node:http';
import type { IncomingMessage, Server, ServerResponse } from 'node:http';
import type { AddressInfo } from 'node:net';

import type { Clock } from '../clock.ts';
// @ts-expect-error TS5097: node runs the .ts sources directly and tsconfig has no allowImportingTsExtensions.
import { createCoreClient } from '../core_client/index.ts';
// @ts-expect-error TS5097: see above.
import { startLive } from '../live/index.ts';
import type { LiveEvent, LiveStartError } from '../live/index.ts';
// @ts-expect-error TS5097: see above.
import { createOutboxSender } from '../outbox_send/index.ts';
// @ts-expect-error TS5097: see above.
import { TimerClock } from '../timer_clock/index.ts';
import type { TimerClockOptions } from '../timer_clock/index.ts';
// @ts-expect-error TS5097: see above.
import { createWebhookHandler, openWebhookQueue } from '../webhook_queue/index.ts';
import type { QueueEntry } from '../webhook_queue/index.ts';
// @ts-expect-error TS5097: see above.
import { createGowaHttpSender } from './gowa_http.ts';
import type { Fetch } from './gowa_http.ts';

export const WEBHOOK_PATH = '/webhook';

export type Fallback = (req: IncomingMessage, res: ServerResponse) => void | Promise<void>;

export interface ServeOptions {
  host: string;
  port: number;
  queueDir: string;
  coreUrl: string;
  tokenFile: string;
  gowaUrl: string;
  /** WhatsApp sends (FR-41), passed to `startLive`. Anything but `true` is shadow mode. */
  outboundEnabled?: boolean;
  clock: Clock;
  /** Handles every path the server does not own. */
  fallback: Fallback;
  /** Sink for one line of text (no trailing newline). */
  log: (line: string) => void;
  fetch?: Fetch;
}

/** Start-up errors: a kind plus an fs code or config key, never file contents. */
export type ServeStartError =
  | { kind: 'queue'; code: string }
  | LiveStartError
  | { kind: 'listen'; code: string };

export interface Serve {
  /** The bound address; `port` is the real port when 0 was asked for. */
  address: { host: string; port: number };
  /** Stops accepting requests, closes the server, then stops the live loops. */
  close(): Promise<void>;
}

export type ServeStart = { ok: true; value: Serve } | { ok: false; error: ServeStartError };

function json(res: ServerResponse, status: number, body: unknown, headers: Record<string, string> = {}): void {
  if (res.headersSent) return;
  res.statusCode = status;
  for (const [k, v] of Object.entries(headers)) res.setHeader(k, v);
  res.setHeader('content-type', 'application/json');
  res.end(JSON.stringify(body));
}

function errCode(e: unknown): string {
  const code = (e as { code?: unknown }).code;
  return typeof code === 'string' ? code : 'UNKNOWN';
}

export async function startServe(opts: ServeOptions): Promise<ServeStart> {
  const { clock, log } = opts;
  const fetch: Fetch = opts.fetch ?? ((url, init) => globalThis.fetch(url, init));

  const queue = await openWebhookQueue({ dir: opts.queueDir, clock: { nowMs: () => clock.nowUtcMs() } });
  if (!queue.ok) return { ok: false, error: { kind: 'queue', code: queue.error.kind } };

  const live = await startLive(
    { coreBaseUrl: opts.coreUrl, tokenFile: opts.tokenFile, outboundEnabled: opts.outboundEnabled },
    {
      clock,
      queue: queue.value,
      gowa: createGowaHttpSender({ baseUrl: opts.gowaUrl, fetch }),
      fetch,
      stateDir: opts.queueDir,
      createCoreClient,
      createOutboxSender,
      createTimer: (o: TimerClockOptions) => new TimerClock(o),
      log: (e: LiveEvent) => log(JSON.stringify(e)),
    },
  );
  if (!live.ok) return { ok: false, error: live.error };
  const handle = live.value;

  const handler = createWebhookHandler({
    queue: queue.value,
    clock: { nowMs: () => clock.nowUtcMs() },
    handoff: (e: QueueEntry) => handle.handoff(e),
    media: {
      gowaUrl: opts.gowaUrl,
      fetch,
      queueDir: opts.queueDir,
      sleep: (ms: number, signal: AbortSignal) => clock.sleepUntil(clock.monotonicMs() + ms, signal),
    },
  });

  const server: Server = createServer((req, res) => {
    const path = new URL(req.url ?? '/', 'http://localhost').pathname;
    if (path === WEBHOOK_PATH) {
      if (req.method === 'POST') handler.node(req, res);
      else json(res, 405, { error: 'method_not_allowed' }, { allow: 'POST' });
      return;
    }
    Promise.resolve()
      .then(() => opts.fallback(req, res))
      .catch(() => json(res, 500, { error: 'internal' }));
  });
  try {
    await new Promise<void>((resolve, reject) => {
      server.once('error', reject);
      server.listen(opts.port, opts.host, () => {
        server.off('error', reject);
        resolve();
      });
    });
  } catch (e) {
    await handle.stop();
    return { ok: false, error: { kind: 'listen', code: errCode(e) } };
  }
  const bound = server.address() as AddressInfo;

  return {
    ok: true,
    value: {
      address: { host: bound.address, port: bound.port },
      async close() {
        await new Promise<void>((resolve, reject) => {
          server.close((e) => (e === undefined ? resolve() : reject(e)));
          server.closeAllConnections();
        });
        await handle.stop();
      },
    },
  };
}
