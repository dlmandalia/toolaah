# U2.55 defects and notes for the merger

Built to `spec.md` of job 235 (LLD `04-lld/10-delta-v053-{api,data,layout,budgets}.md`). The spec was written while
U2.54 had no code, so the snapshot shape is declared locally in both languages. U2.54 (PR #484) merged before this
build started. Each item below needs a file this unit does not own.

- **(a) Snapshot shape vs `contracts/openapi/paths/pending_delivery.yaml`.** The local shape
  (`toolaah-ui/src/screens/pending_delivery/port.ts`, `crates/toolaah-notify/src/pending_delivery/mod.rs`) is
  `{parties: [{party_id, party_name, buy: [commodity], sell: [commodity]}], grand_totals: {buy: [line], sell: [line]}}`,
  each commodity `{commodity_id, commodity_name, unit_code, booked, delivered, pending, rows: [{promised_date,
  pending, incomplete_qty}]}`, quantities `Qty` (`{value, unit_code}` in the UI). The U2.54 contract differs:
  - `sections` is a flat list of `{party_id, side, booked, delivered, pending, incomplete, short_awaiting_decision,
    commodities}` instead of one entry per party with `buy` / `sell`. An adapter groups consecutive sections by
    `party_id` in the order given.
  - The contract carries no `party_name`, commodity name or `unit_code`, and quantities are bare strings. The
    renderers need display names and a unit (spec assumption), so either the contract gains them or the wiring
    unit joins them from party/commodity reads before calling the screen or M22.
  - `grand` is `[{side, booked, delivered, pending}]`: one total per side **summed across commodities** (U2.54
    defects (h)). ADR-007 forbids showing that, so this unit renders per-commodity/unit grand lines only. The
    contract needs a per-commodity grand (GROUPING SET `(commodity_id, side)`), or the side totals stay unshown.
  - Section-level `booked/delivered/pending` (also cross-commodity) and the `incomplete` /
    `short_awaiting_decision` booleans are not rendered. INCOMPLETE is shown from `incomplete_qty > 0`, as the spec
    asks. Showing `short_awaiting_decision` needs a spec change.
- **(b) Route wiring.** `PendingDeliveryReport` is not mounted in `toolaah-ui/src/routes.tsx`. The wiring unit
  supplies `read: () => Promise<{status, body}>` calling `GET /v1/reports/pending-delivery` with no parameters.
- **(c) Generated types.** `toolaah-ui/src/api/gen/schema.d.ts` has no `getPendingDeliveryReport`, and `Problem.code`
  has no `PENDING_DELIVERY_PARAM` / `PENDING_DELIVERY_ACTOR` / `STATEMENT_TIMEOUT`. The screen reads `code_num`
  and falls back to the HTTP status, so it needs no regeneration to work.
- **(d) Two command matchers.** U2.54 added `toolaah_read::pending_delivery::grammar::is_report_command`; this unit
  adds `toolaah_notify::pending_delivery::is_pending_delivery_command` (same four tokens, same normalising, except
  ASCII-only lowercasing here as the spec says). The WA dispatcher (`wire/wa.rs`, U2.54 defects (d)) should call one
  of them, and the other should be removed through the CR batch.
- **(e) WA dispatcher.** `wire/wa.rs` has to send `pending_delivery_help()` for non-command text and each string of
  `pending_delivery_body(&snapshot)` as its own message for a command. The 3007 retry text and 2027 refusal text
  stay with U2.54.
- **(f) Prototype.** `design/prototype/screens/index.html` has no pending-delivery page. The screen uses only existing
  prototype building blocks (`article.panel`, `h2`, `.row`, `.badge.amber`, `.notice`, `p.help`, `.actions`). The
  `/ui-fidelity` reviewer decides whether a `UI-DEVIATION` line is needed.
