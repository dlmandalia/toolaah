// Red-run stub core: answers only from the published contract fixtures
// (contracts/fixtures/endpoints/{createTrade,getTrade,patchTrade}). It is
// not a model of core. It lets a red run reach the browser steps, so the
// flows fail on UI behaviour and not only on "core not reachable".
//   node stub/contract-core.mjs [port]   (default 18980)
// Red run: TOOLAAH_CORE_URL=http://127.0.0.1:18980 TOOLAAH_E2E_REALLOT_TRADE_ID=101
import http from 'node:http';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { REPO_ROOT } from '../lib/env.mjs';

const fx = (op, f) =>
  JSON.parse(readFileSync(path.join(REPO_ROOT, 'contracts', 'fixtures', 'endpoints', op, f), 'utf8'));
const created = fx('createTrade', 'response.json');
// getTrade fixture (id 101) is pre-seeded as the "allocated" trade.
const seeded = fx('getTrade', 'response.json');
const trades = new Map([[seeded.id, { ...seeded }]]);
let nextId = seeded.id + 1;

const send = (res, status, body, etag) => {
  const h = { 'Content-Type': status >= 400 ? 'application/problem+json' : 'application/json' };
  if (etag != null) h.ETag = String(etag);
  res.writeHead(status, h);
  res.end(JSON.stringify(body));
};

http
  .createServer((req, res) => {
    let raw = '';
    req.on('data', (c) => (raw += c));
    req.on('end', () => {
      const m = new URL(req.url, 'http://x').pathname.match(/^\/v1\/trades(?:\/(\d+))?$/);
      if (!m) return send(res, 404, { code: 'NOT_FOUND', code_num: 1003, status: 404 });
      if (req.method === 'POST' && !m[1]) {
        const body = JSON.parse(raw || '{}');
        const id = nextId++;
        const t = { ...created, ...body, id, ref: `T-${String(id).padStart(4, '0')}` };
        trades.set(id, t);
        return send(res, 201, t, t.version);
      }
      const t = trades.get(Number(m[1]));
      if (!t) return send(res, 404, { code: 'NOT_FOUND', code_num: 1003, status: 404 });
      if (req.method === 'GET') return send(res, 200, t, t.version);
      if (req.method === 'PATCH') {
        if (String(req.headers['if-match']) !== String(t.version)) {
          return send(res, 409, { code: 'VERSION_STALE', code_num: 2001, status: 409 });
        }
        Object.assign(t, JSON.parse(raw || '{}'), { version: t.version + 1, reallot_state: 'DONE' });
        return send(res, 200, t, t.version);
      }
      return send(res, 405, { status: 405 });
    });
  })
  .listen(Number(process.argv[2] ?? 18980), '127.0.0.1');
