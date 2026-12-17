import { test } from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { startServer } from '../src/server.js';

const ISO_UTC = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z$/;

// In-process mock bridge: records every webhook body and answers with `status`.
async function startMockBridge(status = 200) {
  const received = [];
  const server = http.createServer((req, res) => {
    let body = '';
    req.setEncoding('utf8');
    req.on('data', (c) => { body += c; });
    req.on('end', () => {
      received.push({ method: req.method, url: req.url, contentType: req.headers['content-type'], body });
      res.writeHead(status, { 'content-type': 'application/json' });
      res.end('{}');
    });
  });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  const { port } = server.address();
  return {
    url: `http://127.0.0.1:${port}/webhook`,
    received,
    close: () => new Promise((r) => server.close(r)),
  };
}

// A port that was open a moment ago and is now closed.
async function closedPort() {
  const s = http.createServer();
  await new Promise((r) => s.listen(0, '127.0.0.1', r));
  const { port } = s.address();
  await new Promise((r) => s.close(r));
  return port;
}

async function json(base, method, path, body) {
  const init = { method };
  if (body !== undefined) {
    init.headers = { 'content-type': 'application/json' };
    init.body = typeof body === 'string' ? body : JSON.stringify(body);
  }
  const res = await fetch(base + path, init);
  return { status: res.status, body: await res.json() };
}

async function sends(base) {
  const { status, body } = await json(base, 'GET', '/test/sends');
  assert.equal(status, 200);
  return body;
}

test('gowa_stub_implements_port_against_mock', async (t) => {
  const bridge = await startMockBridge(202);
  const stub = await startServer({ port: 0, host: '127.0.0.1', bridgeUrl: bridge.url });
  t.after(async () => { await stub.close(); await bridge.close(); });
  const base = stub.url;

  await t.test('healthz returns 200 JSON', async () => {
    const r = await json(base, 'GET', '/healthz');
    assert.equal(r.status, 200);
    assert.equal(r.body.status, 'ok');
  });

  await t.test('three send kinds return unique ids and are recorded in order', async () => {
    const text = await json(base, 'POST', '/send/message', { phone: '911', message: 'hi', reply_message_id: 'ABC' });
    assert.equal(text.status, 200);
    assert.equal(text.body.code, 'SUCCESS');
    assert.equal(text.body.message, 'Success');

    const reaction = await json(base, 'POST', '/message/ABC/reaction', { phone: '911', emoji: '👍' });
    assert.equal(reaction.status, 200);
    assert.equal(reaction.body.code, 'SUCCESS');

    const form = new FormData();
    form.append('phone', '911');
    form.append('caption', 'menu');
    form.append('file', new Blob([new Uint8Array([1, 2, 3, 4, 5])], { type: 'application/pdf' }), 'menu.pdf');
    const fileRes = await fetch(base + '/send/file', { method: 'POST', body: form });
    const file = { status: fileRes.status, body: await fileRes.json() };
    assert.equal(file.status, 200);
    assert.equal(file.body.code, 'SUCCESS');

    const ids = [text, reaction, file].map((r) => r.body.results.message_id);
    for (const id of ids) assert.ok(typeof id === 'string' && id.length > 0);
    assert.equal(new Set(ids).size, 3);

    const list = await sends(base);
    assert.equal(list.length, 3);
    assert.deepEqual(list.map((r) => r.seq), [1, 2, 3]);
    assert.deepEqual(list.map((r) => r.kind), ['text', 'reaction', 'file']);
    assert.deepEqual(list.map((r) => r.path), ['/send/message', '/message/ABC/reaction', '/send/file']);
    assert.deepEqual(list.map((r) => r.message_id), ids);
    assert.deepEqual(list[0].fields, { phone: '911', message: 'hi', reply_message_id: 'ABC' });
    assert.deepEqual(list[1].fields, { message_id: 'ABC', phone: '911', emoji: '👍' });
    assert.deepEqual(list[2].fields, {
      phone: '911', caption: 'menu', file_name: 'menu.pdf', content_type: 'application/pdf', size: 5,
    });
    for (const r of list) assert.match(r.received_at, ISO_UTC);
  });

  await t.test('fixture webhook reaches the bridge with the exact JSON', async () => {
    const fixture = JSON.parse(await readFile(new URL('../fixtures/inbound_text.json', import.meta.url), 'utf8'));
    const r = await json(base, 'POST', '/test/webhook', { fixture: 'inbound_text' });
    assert.equal(r.status, 200);
    assert.equal(r.body.bridge_status, 202);
    assert.match(r.body.t0, ISO_UTC);
    const got = bridge.received.at(-1);
    assert.equal(got.method, 'POST');
    assert.equal(got.url, '/webhook');
    assert.match(got.contentType, /^application\/json/);
    assert.deepEqual(JSON.parse(got.body), fixture);
  });

  await t.test('inline payload webhook reaches the bridge with the exact JSON', async () => {
    const payload = { event: 'message', payload: { id: 'X1', body: 'hello' } };
    const r = await json(base, 'POST', '/test/webhook', { payload });
    assert.equal(r.status, 200);
    assert.equal(r.body.bridge_status, 202);
    assert.deepEqual(JSON.parse(bridge.received.at(-1).body), payload);
    assert.equal(bridge.received.length, 2);
  });

  await t.test('reset empties the list', async () => {
    const r = await json(base, 'POST', '/test/reset');
    assert.equal(r.status, 200);
    assert.deepEqual(await sends(base), []);
  });
});

test('gowa_stub_errors_typed_zero_writes', async (t) => {
  const bridge = await startMockBridge();
  const stub = await startServer({ port: 0, host: '127.0.0.1', bridgeUrl: bridge.url });
  const noBridge = await startServer({ port: 0, host: '127.0.0.1' });
  const deadBridge = await startServer({
    port: 0, host: '127.0.0.1', bridgeUrl: `http://127.0.0.1:${await closedPort()}/webhook`,
  });
  t.after(async () => {
    await stub.close(); await noBridge.close(); await deadBridge.close(); await bridge.close();
  });

  const cases = [
    ['malformed JSON on /send/message', stub, 'POST', '/send/message', '{"phone":', 400, 'BAD_JSON'],
    ['malformed JSON on reaction', stub, 'POST', '/message/A/reaction', 'nope', 400, 'BAD_JSON'],
    ['malformed JSON on /test/webhook', stub, 'POST', '/test/webhook', '{', 400, 'BAD_JSON'],
    ['message missing', stub, 'POST', '/send/message', { phone: '911' }, 400, 'MISSING_FIELD'],
    ['phone missing', stub, 'POST', '/send/message', { message: 'hi' }, 400, 'MISSING_FIELD'],
    ['phone not a string', stub, 'POST', '/send/message', { phone: 911, message: 'hi' }, 400, 'MISSING_FIELD'],
    ['reply_message_id not a string', stub, 'POST', '/send/message', { phone: '9', message: 'hi', reply_message_id: 1 }, 400, 'MISSING_FIELD'],
    ['body is an array', stub, 'POST', '/send/message', [], 400, 'MISSING_FIELD'],
    ['emoji missing', stub, 'POST', '/message/A/reaction', { phone: '911' }, 400, 'MISSING_FIELD'],
    ['webhook with neither', stub, 'POST', '/test/webhook', {}, 400, 'MISSING_FIELD'],
    ['webhook with both', stub, 'POST', '/test/webhook', { fixture: 'inbound_text', payload: {} }, 400, 'MISSING_FIELD'],
    ['webhook payload not an object', stub, 'POST', '/test/webhook', { payload: 'x' }, 400, 'MISSING_FIELD'],
    ['unknown route', stub, 'GET', '/nope', undefined, 404, 'NOT_FOUND'],
    ['unknown nested route', stub, 'POST', '/send/sticker', { phone: '1' }, 404, 'NOT_FOUND'],
    ['wrong method on /healthz', stub, 'POST', '/healthz', undefined, 405, 'METHOD_NOT_ALLOWED'],
    ['wrong method on /send/message', stub, 'GET', '/send/message', undefined, 405, 'METHOD_NOT_ALLOWED'],
    ['wrong method on reaction', stub, 'GET', '/message/A/reaction', undefined, 405, 'METHOD_NOT_ALLOWED'],
    ['wrong method on /test/sends', stub, 'POST', '/test/sends', undefined, 405, 'METHOD_NOT_ALLOWED'],
    ['traversal fixture name', stub, 'POST', '/test/webhook', { fixture: '../package' }, 404, 'UNKNOWN_FIXTURE'],
    ['absent fixture', stub, 'POST', '/test/webhook', { fixture: 'no_such_fixture' }, 404, 'UNKNOWN_FIXTURE'],
    ['no bridge URL', noBridge, 'POST', '/test/webhook', { payload: {} }, 409, 'NO_BRIDGE_URL'],
    ['bridge on a closed port', deadBridge, 'POST', '/test/webhook', { payload: {} }, 502, 'BRIDGE_UNREACHABLE'],
  ];

  for (const [name, server, method, path, body, status, code] of cases) {
    await t.test(`${name} -> ${status} ${code}`, async () => {
      const r = await json(server.url, method, path, body);
      assert.equal(r.status, status);
      assert.equal(r.body.code, code);
      assert.equal(typeof r.body.message, 'string');
      assert.ok(r.body.message.length > 0);
    });
  }

  await t.test('/send/file without a file part -> 400 MISSING_FIELD', async () => {
    const form = new FormData();
    form.append('phone', '911');
    const res = await fetch(stub.url + '/send/file', { method: 'POST', body: form });
    assert.equal(res.status, 400);
    assert.equal((await res.json()).code, 'MISSING_FIELD');
  });

  await t.test('/send/file with a non-multipart body -> 400 MISSING_FIELD', async () => {
    const r = await json(stub.url, 'POST', '/send/file', { phone: '911' });
    assert.equal(r.status, 400);
    assert.equal(r.body.code, 'MISSING_FIELD');
  });

  await t.test('nothing was recorded and the servers are still up', async () => {
    for (const s of [stub, noBridge, deadBridge]) {
      assert.deepEqual(await sends(s.url), []);
      assert.equal((await json(s.url, 'GET', '/healthz')).status, 200);
    }
    assert.equal(bridge.received.length, 0);
  });
});

test('AT-NFR-1-a: webhook t0 and send received_at are readable and ordered', async (t) => {
  const bridge = await startMockBridge();
  const stub = await startServer({ port: 0, host: '127.0.0.1', bridgeUrl: bridge.url });
  t.after(async () => { await stub.close(); await bridge.close(); });

  const hook = await json(stub.url, 'POST', '/test/webhook', { fixture: 'inbound_text' });
  assert.equal(hook.status, 200);
  const send = await json(stub.url, 'POST', '/send/message', { phone: '911', message: 'reply' });
  assert.equal(send.status, 200);
  const [rec] = await sends(stub.url);

  assert.match(hook.body.t0, ISO_UTC);
  assert.match(rec.received_at, ISO_UTC);
  const t0 = Date.parse(hook.body.t0);
  const t7 = Date.parse(rec.received_at);
  assert.ok(Number.isFinite(t0) && Number.isFinite(t7));
  assert.ok(t7 >= t0, `received_at ${rec.received_at} < t0 ${hook.body.t0}`);
});

test('CR-177: GET /statics/media/<name> serves fixtures/media with the type by extension', async (t) => {
  const stub = await startServer({ port: 0, host: '127.0.0.1' });
  const dir = await mkdtemp(join(tmpdir(), 'stub-media-'));
  await mkdir(join(dir, 'media'));
  for (const name of ['a.png', 'b.JPG', 'c.bin', 'noext']) await writeFile(join(dir, 'media', name), name);
  const other = await startServer({ port: 0, host: '127.0.0.1', fixturesDir: pathToFileURL(`${dir}/`) });
  t.after(async () => { await stub.close(); await other.close(); await rm(dir, { recursive: true, force: true }); });

  const shipped = [
    ['packing_list.pdf', 'application/pdf'],
    ['allotment.xlsx', 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet'],
    ['photo.jpeg', 'image/jpeg'],
  ];
  for (const [name, type] of shipped) {
    const res = await fetch(`${stub.url}/statics/media/${name}`);
    assert.equal(res.status, 200, name);
    assert.equal(res.headers.get('content-type'), type, name);
    const want = await readFile(new URL(`../fixtures/media/${name}`, import.meta.url));
    assert.deepEqual(Buffer.from(await res.arrayBuffer()), want, name);
    assert.equal(res.headers.get('content-length'), String(want.length));
  }
  for (const [name, type] of [['a.png', 'image/png'], ['b.JPG', 'image/jpeg'], ['c.bin', 'application/octet-stream'], ['noext', 'application/octet-stream']]) {
    const res = await fetch(`${other.url}/statics/media/${name}`);
    assert.equal(res.status, 200, name);
    assert.equal(res.headers.get('content-type'), type, name);
    assert.equal(await res.text(), name);
  }

  for (const path of ['..%2fREADME.md', '..%2F..%2Fpackage.json', '%2e%2e', 'no_such.pdf', 'a%20b.pdf', 'a:b', '', 'x/y']) {
    const res = await fetch(`${stub.url}/statics/media/${path}`);
    assert.equal(res.status, 404, path);
    assert.equal((await res.json()).code, 'NOT_FOUND', path);
  }
  const post = await fetch(`${stub.url}/statics/media/photo.jpeg`, { method: 'POST' });
  assert.equal(post.status, 405);
  assert.equal((await post.json()).code, 'METHOD_NOT_ALLOWED');
  assert.deepEqual(await sends(stub.url), []);
});

test('CR-177: the media webhook fixtures are the real GOWA flat shape', async () => {
  const want = {
    inbound_image: (p) => p.image === 'statics/media/photo.jpeg',
    inbound_image_caption: (p) => p.image.path === 'statics/media/photo.jpeg' && p.image.caption === p.body,
    inbound_document_pdf: (p) => p.document.path === 'statics/media/packing_list.pdf' && typeof p.document.caption === 'string',
    inbound_document_xlsx: (p) => p.document.path === 'statics/media/allotment.xlsx',
    inbound_document_url_only: (p) => typeof p.document.url === 'string' && p.document.path === undefined && typeof p.document.filename === 'string',
  };
  for (const [name, check] of Object.entries(want)) {
    const body = JSON.parse(await readFile(new URL(`../fixtures/${name}.json`, import.meta.url), 'utf8'));
    assert.equal(body.event, 'message', name);
    for (const k of ['id', 'chat_id', 'from']) assert.equal(typeof body.payload[k], 'string', `${name} ${k}`);
    assert.ok(check(body.payload), name);
  }
});
