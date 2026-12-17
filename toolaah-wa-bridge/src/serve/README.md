# src/serve: bridge runtime (CR-154)

`startServe` in `index.ts` is the running bridge: one `node:http` server that takes the GOWA
webhook and starts the live loops of `src/live` (04-lld/02-w2-wiring.md §4). It is the entry the
prod image (#798) can reuse with its own clock and fallback; today only the test entry
`src/main.ts` starts it.

## Flags (`src/main.ts`)

Config is by flags only (ADR-014); nothing here reads environment variables.

| Flag | Meaning |
|---|---|
| `--core-url <url>` | core base URL, e.g. `http://toolaah-core:8080` |
| `--token-file <path>` | the bridge bearer file (`core_bridge_token`); read once by `startLive`, trimmed |
| `--gowa-url <url>` | GOWA base URL, e.g. `http://toolaah-gowa-stub:8080` |
| `--queue-dir <path>` | queue directory: `queue.log`, `holding.log` and `media/` (CR-177) |

The three live flags go together. With none of them `src/main.ts` starts only the test listener;
with some of them it prints `toolaah-wa-bridge: --core-url, --token-file and --gowa-url go
together` and exits 2.

## Routes

| Request | Answer |
|---|---|
| `POST /webhook` | `createWebhookHandler`: 200 `{"msg_id","state":"QUEUED"}` (a repeated `msg_id` gets 200 and no new hand-off); 400 `invalid_json` / `invalid_payload` / `body_read`; 413; 503 |
| any other method on `/webhook` | 405 `{"error":"method_not_allowed"}` with `Allow: POST` |
| any other path | the caller's `fallback` (the test entry passes the CR-123 test routes: `/healthz`, `/v1/test/clock`, 404) |

Success is 200, not 202: that is what `createWebhookHandler` answers (evidence/CR-154/defects.md).
The body is the real GOWA webhook shape `mapGowaPayload` maps
(`{event, timestamp?, payload: {id, chat_id, from, body?, replied_to_id?, timestamp?}}`; a missing
timestamp becomes the receipt time). The legacy assumed U1.83 shape
(`{chat_id, sender_id, timestamp, message: {id, text?, replied_id?, is_edited?}}`) is still
accepted; a body with a `payload` object is read as the real shape. See
evidence/U1.83/gowa-payload.md.

## Media (CR-177)

A real-shape body with `payload.image` (checked first) or `payload.document` is a file message.
The media fields are no longer dropped (the "media fields … (dropped)" row of
evidence/U1.83/gowa-payload.md is superseded by this table); text, ts and reply mapping stay as
above, so a caption still arrives as `text` from `payload.body`.

| GOWA value | `media_ref` |
|---|---|
| `"statics/media/<name>"` or `{"path": "statics/media/<name>", …}` and the download succeeds | lowercase hex sha256 of the bytes (64 chars) |
| the same, but the download fails (non-200, redirect, network error, 10 s timeout, over 10 485 760 bytes) | `unavailable` |
| `{"url": …}` with no `path` (GOWA auto-download off), any other path (absolute, `..`, `\`, `/` inside `<name>`, `:`, `%`, control characters, scheme or host) | `unavailable` (no fetch) |
| neither key | absent (a text message, mapped exactly as before) |

Download rule: `GET <--gowa-url>/statics/media/<encodeURIComponent(name)>` with
`redirect: 'error'`, no `Authorization` header and a 10 s cut-off; the body is read only up to
10 485 760 bytes. Nothing from the webhook is ever used as a host or scheme. On success the bytes
are written and fsynced to `<queue-dir>/media/<sha256>` before the queue `Q` record, so the
queued `wa_inbound` already carries the final `media_ref` and a restart replays it. The webhook
`t0` is still the arrival time.

Upload: before `POST /v1/wa/inbound`, `src/live` sends `PUT <core-url>/v1/wa/media/<sha256>` with
the raw bytes, the bridge bearer and a `Content-Type` sniffed from the leading bytes (`%PDF-` PDF,
`PK\x03\x04` xlsx, `FF D8 FF` JPEG, `89 50 4E 47` PNG, else `application/octet-stream`), 30 s
per try, inside the same inbound slot. 200 / 201 deletes the local file. 503, a timeout or a
network error retries on the inbound backoff (HELD on the first retry, FAILED 10 min after
`t0`). Any other status logs `{"event":"media_upload_failed","msg_id","status"}` and posts the
inbound with `media_ref: "unavailable"`, so core sends the group its error reply. A text message,
the marker or a missing local file (already uploaded before a restart) makes no PUT.

## Start order

1. `openWebhookQueue({dir: queueDir})`, on the caller's clock.
2. `startLive({coreBaseUrl, tokenFile})` with the core client, outbox sender, `TimerClock`,
   `createGowaHttpSender({baseUrl: gowaUrl})` and `stateDir = queueDir`.
3. `createWebhookHandler` with `LiveHandle.handoff` as the hand-off.
4. Listen on `host:port`.

A failure returns `{ok: false, error}` with a kind and an fs code or config key only:
`queue` (with the queue error kind), `missing_config`, `token_file_unreadable`,
`token_file_empty`, `storage` or `listen`. `src/main.ts` prints
`toolaah-wa-bridge: start failed: <kind>[ <code|key>]` and exits 2. No token or file contents
are held, returned or printed.

## GOWA sender (`gowa_http.ts`)

| Call | Request |
|---|---|
| `sendText(chat, text, quote)` | `POST /send/message` `{phone: chat, message: text, reply_message_id?: quote}` |
| `sendReact(chat, msgId, emoji)` | `POST /message/{msgId}/reaction` `{phone: chat, emoji}` |
| `sendFile(chat, docRef)` | `POST /send/file` multipart `phone`, `file` (bytes of the file at `docRef`, named by its basename) |

A 200 with a non-empty `results.message_id` is `{ok: true, gowa_msg_id}`. Anything else is
`{ok: false, message}` with `http_<status>`, `bad_response`, `network` or `doc_ref_unreadable`;
nothing throws. No GOWA auth, per-call timeout or retry yet.

## Log lines

Each `LiveEvent` is written as one JSON line on stdout, e.g.
`{"event":"inbound_failed","msg_id":"…","kind":"…","status":401}`,
`{"event":"outbox_poll_failed","code":"…","num":500,"retry_in_ms":1000}` or
`{"event":"media_upload_failed","msg_id":"…","status":422}`. They carry msg ids, kinds and codes,
never the token or file bytes.

## Stop

`close()` stops accepting requests, closes open connections, then awaits `LiveHandle.stop()`
(polling, timers and posts end). `src/main.ts` calls it on SIGTERM or SIGINT and exits 0.

## Resolve hook (`ts_specifier_hook.ts`)

`src/live` and `src/outbox_send` import their siblings with `.ts` specifiers, which `tsc` emits
unchanged, so their compiled files do not load (Defect 1 in evidence/CR-154/defects.md). The
`.ts` sources here use the same style so they run under `node --test`. `registerTsSpecifierHook()`
(`node:module` `registerHooks`) rewrites a relative `.ts` specifier to `.js` when the importer is
a `.js` file; `src/main.ts` calls it before it imports `./serve/index.js`. Remove it once the unit
imports are fixed.
