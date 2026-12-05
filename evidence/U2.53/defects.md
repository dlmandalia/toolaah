# U2.53 defects for the merger

Gaps found while building `wire/invoice.rs`, `wire/query_escalate.rs` and the `invoice_supersede` /
`query_escalate` screens. None of them is fixed here: each needs a file outside U2.53's owned paths.

## D1. `ErrorCode` has no 2019-2025 (U2.50, CR-032)
`contracts/errors.toml` and `ErrorCode` in `contracts/ports/src/error.rs` stop at 2012. The wire
builds the RFC 9457 body for 2019 `INVOICE_STATE`, 2020 `INVOICE_CHECK`, 2021 `QUERY_ESCALATE_STATE`,
2022 `DEST_JID_PINNED`, 2023 `BIND_TOKEN_STALE`, 2024 `INVOICE_QUERY_GUARD_TRIPPED` and 2025
`MSG_CLAIM_REQUIRED` itself (`invoice::coded`, marked `TODO(U2.50)`), with the numbers and names of
`04-lld/00-error-codes-2.md`. Once the variants land, `coded` should give way to `Problem`.
2024 is listed as "409 or 400"; the wire answers 409.

## D2. The path files declare `actor` as a string
`contracts/openapi/paths/invoice.yaml` and `query_escalate.yaml` type `actor` as `string,
minLength: 1`. The U2.53 spec (FR-2, Requirement 6) needs a structured actor, `{user, device_id}`
(UI) or `{wa_jid}` (WA), and rejects a bare string. The wire takes the structured shape. The
contract should change to a `oneOf` of the two objects. Also:
- `POST /invoices` and `POST /invoices/{id}/bind-prompt` have no `actor` property
  (`additionalProperties: false`), but every write route takes one here.
- The UI confirm route takes only a UI actor and the WA route only a WA actor (422 otherwise).

## D3. No adapters from the seams to U2.51 / U2.52, no app mount
- `InvoiceApi` (in `wire/invoice.rs`) has no implementation over `toolaah_docs::invoice::txn`.
  U2.52 exports no read for "which (old, new) pair does this token name" (`InvoiceApi::token_pair`),
  and its WA channel is `ConfirmChannel::Wa { msg_claim_key: String }` where the contract has
  `msg_claim_id: int64`.
- `EscalateApi` (in `wire/query_escalate.rs`) has no implementation: `toolaah-asks`, which holds
  the U2.51 escalate txn, is not a dependency of `toolaah-core-bin`, and U2.51 exports no banner
  page read.
- Neither router is mounted in `app.rs` / `state.rs`.

## D4. `src/api/gen` has no invoice, escalate or banner operations
The two path files are not referenced from `core-v1.yaml`, so `npm run gen:api` emits nothing for
them. Each screen's `port.ts` declares types that mirror the path files; switch them to the
generated types after the `$ref`s land. Registering both screens in `toolaah-ui/src/routes.tsx` is
left to the merger.

## D5. Only the bridge headers are checked here
Every write checks the bridge bearer first, the same way `wire/contacts.rs::authorize` does.
- A wrong bearer is 401 / 1005.
- `X-Source: wa` without a bearer is 401 / 1005.
- The WA confirm, or any `{wa_jid}` actor, without a valid bearer is 401 / 1005.
- `X-Source: wa` with a UI actor is 422.

The path files also list `Idempotency-Key` and `X-Actor`. These handlers do not check them; the
NFR-17 replay (same pair, same ask) is U2.51/U2.52's stored first result. When the routers are
mounted, consider a body cap for the `POST /invoices` `payload` (axum's default limit is 2 MB).

## D6. The token check is not the only guard
`confirm` asks `InvoiceApi::token_pair` and then calls `InvoiceApi::confirm` as two separate
calls. When the D3 adapter is written, U2.52's confirm txn must still check the token again
inside its lock (`InvoiceError::BindTokenStale`).
