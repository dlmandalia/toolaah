// CR-154 (D-634): createGowaHttpSender against a fake GOWA on 127.0.0.1:0 (the stub's routes).
import assert from 'node:assert/strict';
import * as fsp from 'node:fs/promises';
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';

import { createGowaHttpSender } from '../../src/serve/gowa_http.ts';
import { GROUP_CHAT, fakeServer, reply } from './helpers.ts';

const ok = (id: string) => ({ code: 'SUCCESS', message: 'Success', results: { message_id: id } });
const fetchFn = (url: string, init: RequestInit): Promise<Response> => fetch(url, init);

test('7e: sendText, sendReact and sendFile send the GOWA request shapes and map 200 to gowa_msg_id', async (t) => {
  const gowa = await fakeServer((_, res) => reply(res, 200, ok(`G${gowa.seen.length}`)));
  const root = await fsp.mkdtemp(join(tmpdir(), 'wa-bridge-gowa-'));
  t.after(async () => {
    await gowa.close();
    await fsp.rm(root, { recursive: true, force: true });
  });
  const sender = createGowaHttpSender({ baseUrl: `${gowa.url}/`, fetch: fetchFn });

  assert.deepEqual(await sender.sendText(GROUP_CHAT, 'hello', null), { ok: true, gowa_msg_id: 'G1' });
  assert.deepEqual(await sender.sendText(GROUP_CHAT, 'again', 'QUOTED1'), { ok: true, gowa_msg_id: 'G2' });
  assert.deepEqual(await sender.sendReact(GROUP_CHAT, 'A/B 1', '👀'), { ok: true, gowa_msg_id: 'G3' });
  const doc = join(root, 'invoice 7.pdf');
  await fsp.writeFile(doc, 'PDF-BYTES');
  assert.deepEqual(await sender.sendFile(GROUP_CHAT, doc), { ok: true, gowa_msg_id: 'G4' });

  const [text, quoted, react, file] = gowa.seen;
  assert.equal(text.method, 'POST');
  assert.equal(text.path, '/send/message');
  assert.equal(text.headers['content-type'], 'application/json');
  assert.deepEqual(JSON.parse(text.body.toString('utf8')), { phone: GROUP_CHAT, message: 'hello' });
  assert.deepEqual(JSON.parse(quoted.body.toString('utf8')), {
    phone: GROUP_CHAT,
    message: 'again',
    reply_message_id: 'QUOTED1',
  });
  assert.equal(react.method, 'POST');
  assert.equal(react.path, '/message/A%2FB%201/reaction');
  assert.deepEqual(JSON.parse(react.body.toString('utf8')), { phone: GROUP_CHAT, emoji: '👀' });
  assert.equal(file.method, 'POST');
  assert.equal(file.path, '/send/file');
  assert.match(String(file.headers['content-type']), /^multipart\/form-data; boundary=/);
  const form = await new Request('http://x/send/file', {
    method: 'POST',
    headers: { 'content-type': String(file.headers['content-type']) },
    body: file.body,
  }).formData();
  assert.equal(form.get('phone'), GROUP_CHAT);
  const part = form.get('file');
  assert.ok(part instanceof File);
  assert.equal(part.name, 'invoice 7.pdf');
  assert.equal(await part.text(), 'PDF-BYTES');
});

test('7e: a 500, a bad body, a refused connection and an unreadable docRef give {ok:false} without throwing', async (t) => {
  let answer: 'error' | 'bad' | 'empty' = 'error';
  const gowa = await fakeServer((_, res) => {
    if (answer === 'error') reply(res, 500, { code: 'INTERNAL' });
    else if (answer === 'bad') res.end('<html>not json</html>');
    else reply(res, 200, { code: 'SUCCESS', results: { message_id: '' } });
  });
  t.after(() => gowa.close());
  const sender = createGowaHttpSender({ baseUrl: gowa.url, fetch: fetchFn });
  assert.deepEqual(await sender.sendText(GROUP_CHAT, 'x', null), { ok: false, message: 'http_500' });
  assert.deepEqual(await sender.sendReact(GROUP_CHAT, 'M1', '👀'), { ok: false, message: 'http_500' });
  answer = 'bad';
  assert.deepEqual(await sender.sendText(GROUP_CHAT, 'x', null), { ok: false, message: 'bad_response' });
  answer = 'empty';
  assert.deepEqual(await sender.sendText(GROUP_CHAT, 'x', null), { ok: false, message: 'bad_response' });
  assert.deepEqual(await sender.sendFile(GROUP_CHAT, join(tmpdir(), 'cr154-no-such-doc.pdf')), {
    ok: false,
    message: 'doc_ref_unreadable',
  });

  // A port that was just closed refuses the connection.
  const closed = createServer();
  await new Promise<void>((resolve) => closed.listen(0, '127.0.0.1', resolve));
  const { port } = closed.address() as AddressInfo;
  await new Promise<void>((resolve) => closed.close(() => resolve()));
  const refused = createGowaHttpSender({ baseUrl: `http://127.0.0.1:${port}`, fetch: fetchFn });
  assert.deepEqual(await refused.sendText(GROUP_CHAT, 'x', null), { ok: false, message: 'network' });
  assert.deepEqual(await refused.sendReact(GROUP_CHAT, 'M1', '👀'), { ok: false, message: 'network' });
});
