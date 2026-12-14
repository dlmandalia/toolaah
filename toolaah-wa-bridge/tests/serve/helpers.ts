// CR-154 test helpers: a fake core and a fake GOWA on node:http port 0, and a GOWA payload in
// the shape mapGowaPayload accepts (test/webhook_queue/fixtures/gowa_text_message.json).
import assert from 'node:assert/strict';
import { createServer, type IncomingMessage, type Server, type ServerResponse } from 'node:http';
import type { AddressInfo } from 'node:net';

export const GROUP_CHAT = '120363000000000000@g.us';

export function gowaGroupMessage(id: string, text = 'hi'): Record<string, unknown> {
  return {
    event: 'message',
    chat_id: GROUP_CHAT,
    sender_id: '919800000001@s.whatsapp.net',
    timestamp: '2026-12-14T10:00:00Z',
    message: { id, text },
  };
}

export interface Seen {
  method: string;
  path: string;
  headers: IncomingMessage['headers'];
  body: Buffer;
}

export type Answer = (seen: Seen, res: ServerResponse) => void;

export interface FakeServer {
  url: string;
  seen: Seen[];
  close(): Promise<void>;
}

/** A node:http server on 127.0.0.1:0 that records every request and answers with `answer`. */
export async function fakeServer(answer: Answer): Promise<FakeServer> {
  const seen: Seen[] = [];
  const server: Server = createServer((req, res) => {
    const chunks: Buffer[] = [];
    req.on('data', (c: Buffer) => chunks.push(c));
    req.on('end', () => {
      const s = {
        method: req.method ?? '',
        path: new URL(req.url ?? '/', 'http://x').pathname,
        headers: req.headers,
        body: Buffer.concat(chunks),
      };
      seen.push(s);
      answer(s, res);
    });
  });
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address() as AddressInfo;
  return {
    url: `http://127.0.0.1:${port}`,
    seen,
    close: () =>
      new Promise<void>((resolve) => {
        server.close(() => resolve());
        server.closeAllConnections();
      }),
  };
}

export function reply(res: ServerResponse, status: number, body?: unknown): void {
  res.statusCode = status;
  if (body === undefined) {
    res.end();
    return;
  }
  res.setHeader('content-type', 'application/json');
  res.end(JSON.stringify(body));
}

/**
 * A fake core: `POST /v1/wa/inbound` gets `inbound` (default 202 IN_PROGRESS, no eyes) and the
 * outbox long-poll is held open until the client aborts it, like core's `wait_ms`, unless
 * `outbox` answers it.
 */
export function fakeCore(opts: { inbound?: Answer; outbox?: Answer } = {}): Promise<FakeServer> {
  return fakeServer((seen, res) => {
    if (seen.path === '/v1/wa/inbound') {
      if (opts.inbound) opts.inbound(seen, res);
      else reply(res, 202, { state: 'IN_PROGRESS', eyes: false });
    } else if (seen.path === '/v1/wa/outbox') {
      if (opts.outbox) opts.outbox(seen, res);
    } else {
      reply(res, 404, {});
    }
  });
}

export const inbounds = (core: FakeServer): Seen[] => core.seen.filter((s) => s.path === '/v1/wa/inbound');

export async function until(cond: () => boolean, what: string): Promise<void> {
  for (let i = 0; i < 1000; i++) {
    if (cond()) return;
    await new Promise((r) => setTimeout(r, 10));
  }
  assert.fail(`timed out waiting for ${what}`);
}
