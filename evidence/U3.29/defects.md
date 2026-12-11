# U3.29 defects: what the suite cannot drive from the test side (2026-12-06)

Checked against `origin/main` at the build commit. Every stack test stays in
`tests/e2e/invoice_query/` and fails loudly on these gaps; no product hook,
route or switch was added (spec req 10). Ids D1-D6 match the comments in
`tests/e2e/invoice_query/api.rs` and `faults.rs`.

## D1. No invoice read route (U2.50 contract, U2.52/U2.53 handler)
`contracts/openapi/paths/invoice.yaml` has only the five writes. The suite
reads state through an assumed `GET /v1/invoices/{id}` -> `{id, status,
version, invoice_no, ...}` (`Iq::invoice`). Needed by `s111_82_83_supersede`,
`fr156_prompt_without_confirm_no_supersede` and the two confirm fault tests
(SUPERSEDED / CURRENT / RECEIVED and the CAS versions for `expected_versions`).

## D2. No read of `invoice_adjust` rows (U2.50 contract, U2.52)
"Exactly one adjust" is read from an assumed `adjusts: [{id, old_invoice_id,
new_invoice_id, delta_paise}]` member of the D1 read (`Iq::adjusts`). The
confirm reply's optional `adjust_id` is also checked when present.

## D3. No read of `query_escalate` outbox rows per ask (U2.50 contract, U2.51)
Core routes only `/v1/outbox/held*`. Row state (CLAIMED / UNKNOWN / HELD /
DONE, never NEW or DEAD) and the "1 outbox row" counts use an assumed
`GET /v1/outbox?kind=query_escalate&ask_id=` -> `{items:[{id, kind, state,
ask_id}]}` (`Iq::qe_rows`). Needed by every escalate test.

## D4. No ask lookup by inbound message (U2.51 / M20)
v0.48 has no create-ask route, so the suite raises a group query through the
stub `/test/webhook` and finds the OPEN ask in `GET /v1/pending` by message
id (`Iq::ask_for_msg`). `read.yaml` does not name a message-id field on
pending items; if none is exposed the ask cannot be found and the escalate
tests fail at setup.

## D5. No `GET /v1/dest-jid`, and no way to remove a `dest_jid` (U2.50 contract, U2.51/U2.53)
- `query_escalate.yaml` has only `PUT /dest-jid/{jid}`; the read named in
  budgets §1 ("banners / dest-jid GET") is not in the contract or routed.
  The `dipen_admin` / `lks_group` JID filter (spec req 4) reads this list.
- api §1 says `PUT` with an empty class removes the row, but the contract's
  `class` enum is `[lks_group, dipen_admin]` and the wire rejects `""` (422).
  `empty_dest_banner_unknown_no_send` therefore cannot reach "no
  `dipen_admin` destination" from the test side.

## D6. `dest_jid` restore version (U2.50 contract)
`DestGuard` puts removed rows back with `expected_version: 0` ("INSERT starts
at allowlist_version 1"). That is only right if a removal deletes the row
(D5). If removal becomes a reclassify, the restore must send the current
version instead.

## D7. `/wa/outbox/{id}/fail` and `/unknown` are not routed in core (U2.47/U2.49 handlers; contract in `booking_post.yaml`)
Core routes only `/wa/outbox` and `/wa/outbox/{id}/ack`
(`crates/toolaah-api/src/routes/wa.rs`). `no_clerk_resend_from_held` (three
`local_log` fails -> HELD) and `no_clerk_resend_from_unknown` (`/unknown`)
need both. The contract also scopes them to `booking_post` rows; v0.48
`query_escalate.yaml` line 3 defers the `query_escalate` case to the same
files.

## D8. The bridge pull item has no `query_escalate` kind, `attempt_no` or `ask_id` (U2.50 contract, U2.51)
`wa.yaml` `GET /wa/outbox` items: `kind` enum `[reply, react, file,
holding]`, and no `attempt_no` or `ask_id`. Acting as the bridge, the suite
matches the claimed row by `id == outbox_id` from the escalate reply and
needs `attempt_no` for `/fail` and `/unknown` (it defaults to 1 when absent).

## D9. The invoice and escalate routers are not mounted (U2.53, see `evidence/U2.53/defects.md` D3)
`crates/toolaah-core-bin/src/wire/invoice.rs` and `query_escalate.rs` have no
`pub fn wire`, so the wire registry mounts nothing for them and there are no
adapters to U2.51/U2.52. On a running core every v0.48 route above is 404.

## D10. `actor` shape: contract string vs wire object (U2.50 / U2.53, see `evidence/U2.53/defects.md` D2)
The path files type `actor` as a string; the U2.53 wire takes `{user,
device_id}` and rejects a string. The suite follows the contract (spec req
5) and sends `"holdout-e2e/u329-device"`; it changes in `api.rs` only once
the contract does.

## D11. No `GET /v1/issuers` (U2.50 contract, U2.52)
`Iq::issuer_id` takes the first issuer for `POST /v1/invoices`; no issuer
read is routed. A seeded issuer id would need a documented fixture instead.

## D12. Fault injection is timing-based, not a hook (03-hld-test §2)
3001 at BEGIN stops `toolaah-postgres-standby`; 3006 on COMMIT pauses it
(`faults.rs`). Both sit behind `ServiceGuard`, which restores the service
and waits for health on drop. No product hook exists or was added; whether
a paused standby yields 3006 rather than a timeout is unverified until the
stack runs.

## Stack
`compose.test.yml` is on main, but its `full` profile images
(`toolaah-core:test`, `toolaah-wa-bridge:test`, `toolaah-gowa-stub:test`) are
not built on this host and the file has no build recipe. See the
`STACK-GAP:` lines in `linux.log` and `windows.log`.
