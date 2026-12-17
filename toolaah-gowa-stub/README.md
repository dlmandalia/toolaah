# toolaah-gowa-stub

Test-only stand-in for GOWA (go-whatsapp-web-multidevice) in the `compose.test.yml` stack
(03-hld-test.md §2, module M36, unit U1.109). It records the bridge's sends and posts inbound
webhooks from fixtures. It never ships in a production image.

Node 22 built-ins only: no npm dependencies, no lockfile.

## Run

```sh
npm --prefix toolaah-gowa-stub test          # node --test, in-process mock bridge, no Docker
node toolaah-gowa-stub/src/cli.js --port 18083 --bridge-url http://127.0.0.1:8090/webhook
docker build -t toolaah-gowa-stub:test toolaah-gowa-stub
docker run --rm -p 127.0.0.1:18083:8080 toolaah-gowa-stub:test --port 8080 --bridge-url http://toolaah-wa-bridge:8080/webhook
```

The image's entry point is `node src/cli.js`; Compose passes flags in `command:`.

## CLI flags

Config comes from flags only. No environment variables are read (ADR-014).

| Flag | Default | Meaning |
|---|---|---|
| `--port <n>` | `8080` | Listen port (0-65535) on `0.0.0.0`. |
| `--bridge-url <url>` | none | Where `POST /test/webhook` delivers inbound webhooks. Without it, webhooks fail with `NO_BRIDGE_URL`. |

Any other argument, or a flag without a value, exits with code 2 and a one-line message on stderr.

## Endpoints

All request and response bodies are JSON (`content-type: application/json`) unless noted.

| Method | Path | Kind |
|---|---|---|
| GET | `/healthz` | health |
| POST | `/send/message` | mirrors GOWA |
| POST | `/message/:message_id/reaction` | mirrors GOWA |
| POST | `/send/file` | mirrors GOWA |
| GET | `/statics/media/:name` | mirrors GOWA (auto-downloaded media) |
| POST | `/test/webhook` | test control only |
| GET | `/test/sends` | test control only |
| POST | `/test/reset` | test control only |

### GET /healthz

Request: no body. Response `200`:

```json
{"status":"ok"}
```

### POST /send/message (mirrors GOWA)

Text message, optionally a reply.

```json
{"phone":"919800000001","message":"hi","reply_message_id":"3EB0..."}
```

`phone` and `message` are required non-empty strings; `reply_message_id` is an optional non-empty string.
Response `200`:

```json
{"code":"SUCCESS","message":"Success","results":{"message_id":"3EB0<20 hex>","status":"Message sent to 919800000001"}}
```

### POST /message/:message_id/reaction (mirrors GOWA)

`:message_id` is the message being reacted to (percent-decoded).

```json
{"phone":"919800000001","emoji":"👍"}
```

Both fields are required non-empty strings. Response `200`:

```json
{"code":"SUCCESS","message":"Success","results":{"message_id":"3EB0<20 hex>","status":"Reaction sent to 919800000001"}}
```

### POST /send/file (mirrors GOWA)

`multipart/form-data` with parts:

| Part | Required | Value |
|---|---|---|
| `phone` | yes | non-empty string |
| `file` | yes | file part (name and content type taken from the part) |
| `caption` | no | string |

Response `200`:

```json
{"code":"SUCCESS","message":"Success","results":{"message_id":"3EB0<20 hex>","status":"File sent to 919800000001"}}
```

Every successful send returns a fresh, unique `results.message_id`; the bridge uses it as
`gowa_msg_id` in `contracts/schemas/wa_ack.schema.json`.

### GET /statics/media/:name (mirrors GOWA)

GOWA stores auto-downloaded media under `statics/media/` and names it in the webhook; the bridge
downloads it from here (CR-177). Serves `fixtures/media/<name>` as raw bytes, `200` with
`content-type` by extension: `.pdf` `application/pdf`, `.xlsx`
`application/vnd.openxmlformats-officedocument.spreadsheetml.sheet`, `.jpeg` / `.jpg` `image/jpeg`,
`.png` `image/png`, anything else `application/octet-stream`. `:name` is taken as sent (no
percent-decoding) and must match `^[A-Za-z0-9._-]+$` and not be `.` or `..`; any other name, a
missing file or a deeper path is `404` `NOT_FOUND`. Any method other than GET is `405`. Nothing is
recorded.

Shipped media: `packing_list.pdf` (a text PDF in the M28 pdf reader's strict layout: `PACKING LIST`,
an invoice number, `Bar No  Weight (kg)` and three `bar_no weight` rows with a total),
`allotment.xlsx` (one sheet, `Party` / `Bar No` / `Weight`, two rows, the M28 xlsx reader's layout)
and `photo.jpeg` (an 8x8 JPEG).

### POST /test/webhook (test control only)

Body has exactly one of:

```json
{"fixture":"inbound_text"}
```

```json
{"payload":{"event":"message","payload":{"id":"X1","body":"hello"}}}
```

`fixture` loads `fixtures/<name>.json`; the name must match `^[A-Za-z0-9_-]+$`. `payload` must be a JSON object.
The stub POSTs the JSON unchanged as `application/json` to `--bridge-url` and waits for the reply.
Response `200`:

```json
{"bridge_status":200,"t0":"2026-11-27T10:00:00.123Z"}
```

`bridge_status` is the bridge's HTTP status (any status, including 4xx/5xx). `t0` is the ISO-8601 UTC
time the stub sent the webhook (the t0 point in 03-hld-wa-path.md §2).

Shipped fixtures: `inbound_text` (a GOWA-shaped inbound text message) and, for the CR-177 file
path, `inbound_image` (`"image": "statics/media/photo.jpeg"`), `inbound_image_caption` (`body` plus
`image: {path, caption}`), `inbound_document_pdf` (`document: {path: "statics/media/packing_list.pdf",
caption}`), `inbound_document_xlsx` (`document: {path: "statics/media/allotment.xlsx", caption}`) and
`inbound_document_url_only` (`document: {url, filename}`, GOWA auto-download off). They follow GOWA
docs/webhook-payload.md "Media Messages".

### GET /test/sends (test control only)

Request: no body. Response `200`: the records, in arrival order.

```json
[
  {"seq":1,"kind":"text","path":"/send/message","fields":{"phone":"911","message":"hi","reply_message_id":"ABC"},"message_id":"3EB0...","received_at":"2026-11-27T10:00:00.456Z"},
  {"seq":2,"kind":"reaction","path":"/message/ABC/reaction","fields":{"message_id":"ABC","phone":"911","emoji":"👍"},"message_id":"3EB0...","received_at":"..."},
  {"seq":3,"kind":"file","path":"/send/file","fields":{"phone":"911","caption":"menu","file_name":"menu.pdf","content_type":"application/pdf","size":5},"message_id":"3EB0...","received_at":"..."}
]
```

### POST /test/reset (test control only)

Request: no body. Empties the record list. Response `200`:

```json
{"status":"reset"}
```

## Record shape

| Field | Type | Meaning |
|---|---|---|
| `seq` | integer | 1-based arrival order since start (not reset by `/test/reset`) |
| `kind` | `text` \| `reaction` \| `file` | send kind |
| `path` | string | request path |
| `fields` | object | `text`: `phone`, `message`, `reply_message_id?`; `reaction`: `message_id`, `phone`, `emoji`; `file`: `phone`, `caption?`, `file_name`, `content_type`, `size` (bytes; raw bytes are not kept) |
| `message_id` | string | id returned to the caller |
| `received_at` | string | ISO-8601 UTC receive time (the t7 point in 03-hld-wa-path.md §2) |

Records live in memory only.

## Errors

Every error is `{"code":"<STABLE_CODE>","message":"..."}` and records nothing.

| Case | Status | `code` |
|---|---|---|
| Malformed JSON | 400 | `BAD_JSON` |
| Missing or invalid required field (send endpoints and `/test/webhook`, including both or neither of `fixture`/`payload`; non-multipart body on `/send/file`) | 400 | `MISSING_FIELD` |
| Unknown route, or a `/statics/media/:name` that is not a plain fixture name or has no file | 404 | `NOT_FOUND` |
| Wrong method on a known route | 405 | `METHOD_NOT_ALLOWED` |
| Fixture name not matching `^[A-Za-z0-9_-]+$`, or file absent | 404 | `UNKNOWN_FIXTURE` |
| No bridge URL configured | 409 | `NO_BRIDGE_URL` |
| Bridge unreachable or connection refused | 502 | `BRIDGE_UNREACHABLE` |
| Unexpected failure (for example a fixture file that is not valid JSON) | 500 | `INTERNAL` |
