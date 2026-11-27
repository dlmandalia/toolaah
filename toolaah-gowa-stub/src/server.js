// toolaah-gowa-stub: test stand-in for GOWA (03-hld-test.md §2).
// Records the bridge's sends and posts inbound webhooks from fixtures.
import http from 'node:http';
import { randomBytes } from 'node:crypto';
import { readFile } from 'node:fs/promises';

const DEFAULT_FIXTURES = new URL('../fixtures/', import.meta.url);
const FIXTURE_NAME = /^[A-Za-z0-9_-]+$/;

class HttpError extends Error {
  constructor(status, code, message) {
    super(message);
    this.status = status;
    this.code = code;
  }
}

const missing = (message) => new HttpError(400, 'MISSING_FIELD', message);

function send(res, status, body) {
  const text = JSON.stringify(body);
  res.writeHead(status, { 'content-type': 'application/json', 'content-length': Buffer.byteLength(text) });
  res.end(text);
}

function readBody(req) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    req.on('data', (c) => chunks.push(c));
    req.on('end', () => resolve(Buffer.concat(chunks)));
    req.on('error', reject);
  });
}

async function readJsonObject(req) {
  const raw = (await readBody(req)).toString('utf8');
  let value;
  try {
    value = JSON.parse(raw);
  } catch {
    throw new HttpError(400, 'BAD_JSON', 'request body is not valid JSON');
  }
  if (value === null || typeof value !== 'object' || Array.isArray(value)) {
    throw missing('request body must be a JSON object');
  }
  return value;
}

function requireString(obj, key) {
  if (typeof obj[key] !== 'string' || obj[key].length === 0) throw missing(`"${key}" must be a non-empty string`);
  return obj[key];
}

function optionalString(obj, key) {
  if (obj[key] === undefined) return undefined;
  return requireString(obj, key);
}

const newMessageId = () => `3EB0${randomBytes(10).toString('hex').toUpperCase()}`;

export async function startServer({ port, host = '0.0.0.0', bridgeUrl, fixturesDir = DEFAULT_FIXTURES } = {}) {
  const sends = [];
  let seq = 0;

  function record(kind, path, fields, status) {
    const messageId = newMessageId();
    seq += 1;
    sends.push({ seq, kind, path, fields, message_id: messageId, received_at: new Date().toISOString() });
    return { code: 'SUCCESS', message: 'Success', results: { message_id: messageId, status } };
  }

  async function sendMessage(req) {
    const body = await readJsonObject(req);
    const fields = { phone: requireString(body, 'phone'), message: requireString(body, 'message') };
    const reply = optionalString(body, 'reply_message_id');
    if (reply !== undefined) fields.reply_message_id = reply;
    return record('text', '/send/message', fields, `Message sent to ${fields.phone}`);
  }

  async function reaction(req, path, rawId) {
    let messageId;
    try {
      messageId = decodeURIComponent(rawId);
    } catch {
      throw missing('message_id in the path is not valid percent-encoding');
    }
    const body = await readJsonObject(req);
    const fields = { message_id: messageId, phone: requireString(body, 'phone'), emoji: requireString(body, 'emoji') };
    return record('reaction', path, fields, `Reaction sent to ${fields.phone}`);
  }

  async function sendFile(req) {
    const raw = await readBody(req);
    let form;
    try {
      form = await new Request('http://stub/send/file', {
        method: 'POST',
        headers: { 'content-type': req.headers['content-type'] ?? '' },
        body: raw,
      }).formData();
    } catch {
      throw missing('body must be multipart/form-data with "phone" and "file"');
    }
    const phone = form.get('phone');
    if (typeof phone !== 'string' || phone.length === 0) throw missing('"phone" must be a non-empty string');
    const file = form.get('file');
    if (file === null || typeof file === 'string') throw missing('"file" must be a file part');
    const fields = { phone };
    const caption = form.get('caption');
    if (typeof caption === 'string') fields.caption = caption;
    fields.file_name = file.name;
    fields.content_type = file.type;
    fields.size = file.size;
    return record('file', '/send/file', fields, `File sent to ${phone}`);
  }

  async function webhook(req) {
    const body = await readJsonObject(req);
    const hasFixture = body.fixture !== undefined;
    const hasPayload = body.payload !== undefined;
    if (hasFixture === hasPayload) throw missing('give exactly one of "fixture" or "payload"');
    let payload;
    if (hasFixture) {
      const name = requireString(body, 'fixture');
      if (!FIXTURE_NAME.test(name)) throw new HttpError(404, 'UNKNOWN_FIXTURE', `unknown fixture "${name}"`);
      let text;
      try {
        text = await readFile(new URL(`${name}.json`, fixturesDir), 'utf8');
      } catch {
        throw new HttpError(404, 'UNKNOWN_FIXTURE', `unknown fixture "${name}"`);
      }
      payload = JSON.parse(text);
    } else {
      payload = body.payload;
      if (payload === null || typeof payload !== 'object' || Array.isArray(payload)) {
        throw missing('"payload" must be a JSON object');
      }
    }
    if (!bridgeUrl) throw new HttpError(409, 'NO_BRIDGE_URL', 'no --bridge-url configured');
    const t0 = new Date().toISOString();
    let res;
    try {
      res = await fetch(bridgeUrl, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify(payload),
      });
      await res.arrayBuffer();
    } catch (err) {
      throw new HttpError(502, 'BRIDGE_UNREACHABLE', `bridge unreachable: ${err.cause?.code ?? err.cause?.errors?.[0]?.code ?? err.cause?.message ?? err.message}`);
    }
    return { bridge_status: res.status, t0 };
  }

  // path -> method -> handler. The reaction route has a path parameter, see route().
  const routes = {
    '/healthz': { GET: async () => ({ status: 'ok' }) },
    '/send/message': { POST: sendMessage },
    '/send/file': { POST: sendFile },
    '/test/webhook': { POST: webhook },
    '/test/sends': { GET: async () => sends },
    '/test/reset': {
      POST: async () => {
        sends.length = 0;
        return { status: 'reset' };
      },
    },
  };

  function route(path) {
    if (routes[path]) return routes[path];
    const m = /^\/message\/([^/]+)\/reaction$/.exec(path);
    if (m) return { POST: (req) => reaction(req, path, m[1]) };
    return null;
  }

  async function handle(req, res) {
    const path = new URL(req.url, 'http://stub').pathname;
    const methods = route(path);
    if (!methods) throw new HttpError(404, 'NOT_FOUND', `no route ${path}`);
    const handler = methods[req.method];
    if (!handler) throw new HttpError(405, 'METHOD_NOT_ALLOWED', `${req.method} not allowed on ${path}`);
    send(res, 200, await handler(req));
  }

  const server = http.createServer((req, res) => {
    handle(req, res).catch((err) => {
      if (res.headersSent) return res.destroy();
      if (err instanceof HttpError) return send(res, err.status, { code: err.code, message: err.message });
      send(res, 500, { code: 'INTERNAL', message: String(err?.message ?? err) });
    });
  });

  await new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(port, host, () => {
      server.off('error', reject);
      resolve();
    });
  });
  const addr = server.address();
  const urlHost = host === '0.0.0.0' ? '127.0.0.1' : host;
  return {
    port: addr.port,
    url: `http://${urlHost}:${addr.port}`,
    close: () =>
      new Promise((resolve) => {
        server.close(() => resolve());
        server.closeAllConnections();
      }),
  };
}
