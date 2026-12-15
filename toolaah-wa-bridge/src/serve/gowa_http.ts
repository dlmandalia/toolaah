/**
 * `GowaSender` over the GOWA HTTP API (CR-154; toolaah-gowa-stub/README.md has the same routes):
 * `POST /send/message`, `POST /message/{id}/reaction` and multipart `POST /send/file`. A 200 whose
 * `results.message_id` is a non-empty string is a success. Every other outcome is
 * `{ok: false, message}` with a short kind (`http_<status>`, `bad_response`, `network`,
 * `doc_ref_unreadable`); nothing is thrown. `phone` is the chat JID verbatim and `docRef` is a
 * file path the bridge can read; no contract defines either yet.
 */
import { readFile } from 'node:fs/promises';
import { basename } from 'node:path';

import type { GowaResult, GowaSender } from '../outbox_send/index.ts';

export type Fetch = (url: string, init: RequestInit) => Promise<Response>;

export interface GowaHttpOptions {
  baseUrl: string;
  fetch: Fetch;
}

const failed = (message: string): GowaResult => ({ ok: false, message });

export function createGowaHttpSender(opts: GowaHttpOptions): GowaSender {
  const baseUrl = opts.baseUrl.replace(/\/+$/, '');

  async function call(path: string, init: RequestInit): Promise<GowaResult> {
    let status: number;
    let text: string;
    try {
      const res = await opts.fetch(`${baseUrl}${path}`, { method: 'POST', ...init });
      status = res.status;
      text = await res.text();
    } catch {
      return failed('network');
    }
    if (status !== 200) return failed(`http_${status}`);
    let id: unknown;
    try {
      id = (JSON.parse(text) as { results?: { message_id?: unknown } } | null)?.results?.message_id;
    } catch {
      return failed('bad_response');
    }
    return typeof id === 'string' && id.length > 0 ? { ok: true, gowa_msg_id: id } : failed('bad_response');
  }

  const json = (body: Record<string, string>): RequestInit => ({
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify(body),
  });

  return {
    sendText(chatJid, text, quote) {
      return call('/send/message', json({ phone: chatJid, message: text, ...(quote === null ? {} : { reply_message_id: quote }) }));
    },
    sendReact(chatJid, msgId, emoji) {
      return call(`/message/${encodeURIComponent(msgId)}/reaction`, json({ phone: chatJid, emoji }));
    },
    async sendFile(chatJid, docRef) {
      let bytes: Uint8Array;
      try {
        bytes = await readFile(docRef);
      } catch {
        return failed('doc_ref_unreadable');
      }
      const form = new FormData();
      form.append('phone', chatJid);
      form.append('file', new Blob([bytes]), basename(docRef));
      return call('/send/file', { body: form });
    },
  };
}
