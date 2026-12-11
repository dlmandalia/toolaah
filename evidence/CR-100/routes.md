# CR-100 route audit: REST write routes under `/v1` (2026-12-09, base origin/main 69d04178)

Every POST, PATCH, PUT and DELETE route mounted under `/v1`: from `crates/toolaah-api/src/router.rs`
and `crates/toolaah-api/src/routes/*.rs`, and from the routers in `crates/toolaah-core-bin/src/wire/**`.
GET routes and `/v1/healthz`, `/v1/readyz` are left out.

Columns:
- **key**: the handler refuses a request with no (or an empty) `Idempotency-Key` with 422 / 1001.
- **replays**: a second request with the same key answers the stored first result instead of running
  again.
- **live**: what core-bin answers today. `yes` = the router is mounted with its slot set when a
  `PgDb` is present (`tests/pg_boot.rs` `LIVE`); `503` = `edge::unset_slot` 3004 (`STILL_3004`);
  `401` = the router answers `edge::no_bridge_auth` because core-bin never sets `bridge_auth`
  (`NO_BRIDGE_AUTH`); `no (not mounted)` = the wire router exists and is tested on its own, but
  `crates/toolaah-core-bin/src/app.rs` never merges it (only `wire::pending_delivery::routes`, a GET,
  is mounted), so the path answers 404.
- **CR**: the proposed follow-up group from `design.md` that makes the route replay.

How the key column was read: `api/routes/{stock,alloc,delivery}.rs` share `stock::write_ctx`
(`Idempotency-Key` required, non-empty); `do.rs`, `parties.rs` and `trades.rs` each have a
`write_ctx` that requires it; `settings.rs` checks it in `write`; `asks.rs` and `wa.rs` call
`require_header(headers, "Idempotency-Key")`. In core-bin, `wire/contacts.rs` `write_ctx(headers,
idem)` requires it only when `idem` is `true`; `notes.rs`, `outbound.rs` and `booking_post.rs` call it
with `true` on every write; `invoice.rs` and `query_escalate.rs` go through `invoice::input`, which
never reads the header. No route outside `/wa/*` claims, finishes or replays.

## toolaah-api router (`crates/toolaah-api/src/router.rs`)

| method | path | file | key | replays | live | CR |
|---|---|---|---|---|---|---|
| POST | `/v1/trades` | `crates/toolaah-api/src/routes/trades.rs` | yes | no | 503 | CR-100d |
| PATCH | `/v1/trades/{id}` | `crates/toolaah-api/src/routes/trades.rs` | yes | no | 503 | CR-100d |
| POST | `/v1/trades/{id}/fix` | `crates/toolaah-api/src/routes/trades.rs` | yes | no | 503 | CR-100d |
| POST | `/v1/trades/{id}/cancel` | `crates/toolaah-api/src/routes/trades.rs` | yes | no | 503 | CR-100d |
| POST | `/v1/trades/{id}/side-fix` | `crates/toolaah-api/src/routes/trades.rs` | yes | no | 503 | CR-100d |
| POST | `/v1/trades/{id}/premium` | `crates/toolaah-api/src/routes/trades.rs` | yes | no | 503 | CR-100d |
| POST | `/v1/parties` | `crates/toolaah-api/src/routes/parties.rs` | yes | no | yes | CR-100f |
| PATCH | `/v1/parties/{id}` | `crates/toolaah-api/src/routes/parties.rs` | yes | no | yes | CR-100f |
| POST | `/v1/parties/{id}/aliases` | `crates/toolaah-api/src/routes/parties.rs` | yes | no | yes | CR-100f |
| POST | `/v1/parties/{id}/numbers` | `crates/toolaah-api/src/routes/parties.rs` | yes | no | yes | CR-100f |
| POST | `/v1/parties/{id}/gst-cos` | `crates/toolaah-api/src/routes/parties.rs` | yes | no | yes | CR-100f |
| POST | `/v1/receipts` | `crates/toolaah-api/src/routes/stock.rs` | yes | no | yes | CR-100c |
| PATCH | `/v1/bars/{id}` | `crates/toolaah-api/src/routes/stock.rs` | yes | no | yes | CR-100c |
| POST | `/v1/bars/{id}/same-distinct` | `crates/toolaah-api/src/routes/stock.rs` | yes | no | yes | CR-100c |
| POST | `/v1/allotments/run` | `crates/toolaah-api/src/routes/alloc.rs` | yes | no | yes | CR-100g |
| POST | `/v1/allotments/manual` | `crates/toolaah-api/src/routes/alloc.rs` | yes | no | yes | CR-100g |
| POST | `/v1/deliveries` | `crates/toolaah-api/src/routes/delivery.rs` | yes | no | yes | CR-100g |
| POST | `/v1/dos` | `crates/toolaah-api/src/routes/do.rs` | yes | no | yes | CR-100b |
| POST | `/v1/dos/{id}/approve` | `crates/toolaah-api/src/routes/do.rs` | yes | no | yes | CR-100b |
| PATCH | `/v1/settings/{key}` | `crates/toolaah-api/src/routes/settings.rs` | yes | no | yes | CR-100e |
| POST | `/v1/asks/{id}/answer` | `crates/toolaah-api/src/routes/asks.rs` | yes | no | 401 | CR-100e |
| POST | `/v1/wa/inbound` | `crates/toolaah-api/src/routes/wa.rs` | yes | **yes** | 401 | none (`/wa/*`) |
| POST | `/v1/wa/outbox/{id}/ack` | `crates/toolaah-api/src/routes/wa.rs` | yes | **yes** (1) | 401 | none (`/wa/*`) |

(1) `/wa/*` is out of scope and counted as replaying (issue #692). `/wa/inbound` replays through
`WaFlow` and `msg_claim` (200, stored body, `Idempotent-Replay: true`). The ack stores no body: a
repeated ack is absorbed by the outbox row state and answers 200 with no body.

## core-bin wire routers (`crates/toolaah-core-bin/src/wire/**`)

| method | path | file | key | replays | live | CR |
|---|---|---|---|---|---|---|
| POST | `/v1/parties/{id}/contacts` | `crates/toolaah-core-bin/src/wire/contacts.rs` | yes | no | no (not mounted) | CR-100f |
| PATCH | `/v1/parties/{id}/contacts` | `crates/toolaah-core-bin/src/wire/contacts.rs` | yes | no | no (not mounted) | CR-100f |
| DELETE | `/v1/parties/{id}/contacts` | `crates/toolaah-core-bin/src/wire/contacts.rs` | **no** | no | no (not mounted) | CR-100f |
| PATCH | `/v1/parties/{id}/send-switch` | `crates/toolaah-core-bin/src/wire/contacts.rs` | yes | no | no (not mounted) | CR-100f |
| POST | `/v1/trades/{id}/qty-cut` | `crates/toolaah-core-bin/src/wire/notes.rs` | yes | no | no (not mounted) | CR-100h |
| PATCH | `/v1/notes/{id}` | `crates/toolaah-core-bin/src/wire/notes.rs` | yes | no | no (not mounted) | CR-100h |
| POST | `/v1/notes/{id}/cancel` | `crates/toolaah-core-bin/src/wire/notes.rs` | yes | no | no (not mounted) | CR-100h |
| PATCH | `/v1/settings/products` | `crates/toolaah-core-bin/src/wire/outbound.rs` | yes | no | no (not mounted) | CR-100h |
| PATCH | `/v1/settings/payable-wording` | `crates/toolaah-core-bin/src/wire/outbound.rs` | yes | no | no (not mounted) | CR-100h |
| PATCH | `/v1/settings/lks-allowlist` | `crates/toolaah-core-bin/src/wire/outbound.rs` | yes | no | no (not mounted) | CR-100h |
| PATCH | `/v1/settings/outbox.trading_day_end` | `crates/toolaah-core-bin/src/wire/outbound.rs` | yes | no | no (not mounted) | CR-100h |
| POST | `/v1/settings/outbound-gate/close` | `crates/toolaah-core-bin/src/wire/outbound.rs` | yes | no | no (not mounted) | CR-100h |
| POST | `/v1/settings/outbound-gate/open` | `crates/toolaah-core-bin/src/wire/outbound.rs` | yes | no | no (not mounted) | CR-100h |
| POST | `/v1/outbox/held/{id}/release` | `crates/toolaah-core-bin/src/wire/outbound.rs` | yes | no | no (not mounted) | CR-100h |
| POST | `/v1/outbox/held/{id}/drop` | `crates/toolaah-core-bin/src/wire/outbound.rs` | yes | no | no (not mounted) | CR-100h |
| POST | `/v1/booking-posts/{id}/resend` | `crates/toolaah-core-bin/src/wire/booking_post.rs` | yes | no | no (not mounted) | CR-100h |
| POST | `/v1/booking-posts/{id}/mark-sent` | `crates/toolaah-core-bin/src/wire/booking_post.rs` | yes | no | no (not mounted) | CR-100h |
| POST | `/v1/booking-posts/{id}/drop` | `crates/toolaah-core-bin/src/wire/booking_post.rs` | yes | no | no (not mounted) | CR-100h |
| POST | `/v1/invoices` | `crates/toolaah-core-bin/src/wire/invoice.rs` | **no** | no | no (not mounted) | CR-100h |
| POST | `/v1/invoices/confirm` | `crates/toolaah-core-bin/src/wire/invoice.rs` | **no** | no | no (not mounted) | CR-100h |
| POST | `/v1/invoices/{id}/current` | `crates/toolaah-core-bin/src/wire/invoice.rs` | **no** | no | no (not mounted) | CR-100h |
| POST | `/v1/invoices/{id}/bind-prompt` | `crates/toolaah-core-bin/src/wire/invoice.rs` | **no** | no | no (not mounted) | CR-100h |
| POST | `/v1/wa/invoices/confirm` | `crates/toolaah-core-bin/src/wire/invoice.rs` | **no** | no (2) | no (not mounted) | CR-100h |
| POST | `/v1/asks/{id}/escalate` | `crates/toolaah-core-bin/src/wire/query_escalate.rs` | **no** | no | no (not mounted) | CR-100h |
| PUT | `/v1/dest-jid/{jid}` | `crates/toolaah-core-bin/src/wire/query_escalate.rs` | **no** | no | no (not mounted) | CR-100h |

(2) `/v1/wa/invoices/confirm` sits under `/wa/` but is the invoice router's WA confirm, not the
`routes/wa.rs` replay path; it neither requires the key nor replays.

## Counts

- 48 write routes: 23 in the api router, 25 in core-bin wire routers.
- Replaying: 2, both `/wa/*` in `routes/wa.rs`.
- Requiring the key without replaying: 38. Not requiring it: 8 (`DELETE /v1/parties/{id}/contacts`,
  the five invoice POSTs, `POST /v1/asks/{id}/escalate`, `PUT /v1/dest-jid/{jid}`).
- Path clashes to settle when the wire routers are mounted (not CR-100's): the four
  `PATCH /v1/settings/<name>` in `outbound.rs` overlap the api's `PATCH /v1/settings/{key}`, and
  `notes.rs` `/v1/trades/{id}/qty-cut` sits beside the 503 `/trades*` router.
