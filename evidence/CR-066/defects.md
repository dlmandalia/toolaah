# CR-066 defects: follow-ups for the merger (2026-12-06)

CR-066 renders the v061 working line `booked − delivered − netted = pending` (12-delta-v061-api.md
§7) in the two U2.55 renderers only: `toolaah-ui/src/screens/pending_delivery/` (M32) and
`crates/toolaah-notify/src/pending_delivery/` (M22). Both renderers take a snapshot shape they declare
themselves, so these follow-ups are outside this CR.

## D1: `netted` is not in the OpenAPI contract yet

`contracts/openapi/paths/pending_delivery.yaml` has no `netted` on the commodity working line or on
the grand-total line. CR-062 (job `290-cr-062-m26-consume`) adds `netted` to the M26 report "per
working line and total". The contract and generated types must gain an optional `netted` Qty (same
`{value, unit_code}` form, 1e-4 scale) at line and grand level. `contracts/**` is outside this CR.

## D2: the U2.54 read crate does not carry `netted` yet

`crates/toolaah-read/` (the M26 report seam and its Postgres adapter) does not produce `netted`. CR-062
owns that query change. `crates/toolaah-read/**` is outside this CR.

## D3: the adapter/wiring must map `netted`

When D1 and D2 land, the wiring (U2.55 defects (b): `routes.tsx` for the screen, M22 to the read port)
must map `netted` at line and grand level: the TS screen reads the optional `netted` key, and the Rust
`CommodityPending` / `GrandLine` take `netted: Qty` with 0 meaning absent. Until then every snapshot
has no `netted` (TS) or `netted` 0 (Rust), so production output is unchanged byte for byte.

## Note: identity check only when netted > 0

Both renderers reject a negative `netted`, and a line with `netted` > 0 whose
`booked − delivered − netted ≠ pending` (TS in `bigint`, Rust with `checked_sub` on `e4()`), through
the existing invalid-snapshot path (UI parse error, Rust `VALIDATION`). Lines with `netted` 0 or
missing run no new check, so every input accepted before CR-066 is still accepted.

## Note: no prototype page

`design/prototype/screens/index.html` has no pending-delivery page (evidence/U2.55/defects.md (f)).
The netted > 0 state reuses the existing working-line markup: same element, same classes, one more
`−` term. The `/ui-fidelity` reviewer decides whether a Dipen-approved `UI-DEVIATION` line is needed.
