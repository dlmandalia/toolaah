# CR-110 defects: ported tests kept ignored, and decisions (2026-12-08)

CR-110 (#711) moves the `wire_stock_alloc.rs` and `wire_docs.rs` route tests onto the real
`PgConnector` full DB boot of `e2e_boot_flow` (`common::pg_app` on a `common::full_db` schema). The
tests below fail there on a product or wiring gap, not on a test input. Per the spec (requirement 10)
no product code and no assertion changed: each stays `#[ignore = "...; evidence/CR-110/defects.md <n>"]`.
Linux evidence is in `linux.log`.

## 1: a bar with a live allocation cannot be edited (`at_fr_22_a`)

- Observed: `PATCH /v1/bars/{id}` with a valid `If-Match` on the allotted bar answers
  `409 {"code":"BAR_ALLOCATED","code_num":2003,"detail":"bar has a live allocation",...}`.
  The test expects 200, vN+1 and a live allocation of the trade on the bar (re-allotted).
- Cause: `PgStockService::patch_bar` refuses any bar with a live allocation
  (`crates/toolaah-stock/src/pg/service.rs:103-117`), as the port doc says
  (`contracts/ports/src/service.rs:268`). 02-prd FR-22: "WHEN a user edits or swaps a bar after
  allocation or DO ... SYS SHALL apply it and re-allot in 1 txn, impact shown". The edit-and-re-allot
  path is not wired into `PATCH /bars/{id}`.
- Steps before the edit pass on the real boot: receipt 200, allotment 200, impact preview 200 with a
  body.
- Suggested owner: M10 `StockService` + M12 re-allot (FR-22), new CR.

## 2: a second allotment of an allotted bar is 422/1001, not 409/2003 (`at_nfr_24_a`)

- Observed: with the only silver bar allotted to client 1, `POST /v1/allotments/run` for client 2
  answers `422 {"code":"VALIDATION","code_num":1001,"detail":"no plan fills the run","fields":[{"path":"peti","rule":"infeasible"}],...}`.
  Both tests expect `409` / `2003` (`BAR_ALLOCATED`).
- Cause: the run solves over free bars only (`FREE_BARS`, `crates/toolaah-alloc/src/pg/commit.rs:37-43`,
  `NOT EXISTS` a live allocation), so the allotted bar is never a candidate and the solver reports
  `Infeasible` (`crates/toolaah-alloc/src/commit/flow.rs:218`). `BAR_ALLOCATED` comes only from a
  commit race on the live-bar unique index (`ON CONFLICT ... DO NOTHING`, `commit.rs:53`, mapped at
  `commit.rs:211`). The second allocation is still refused (NFR-24 holds), with a different code.
- Needs a decision: either the run reports `BAR_ALLOCATED` when the requested peti can only be filled
  by allotted bars, or the test plan's expected code for the sequential case changes. Neither is a
  test change this CR may make.
- `wire_stock_alloc` has the same step (client 2's run after client 1 took the only silver bar), after
  defect 4.
- Suggested owner: M12 `AllocService` (NFR-24 error code), or the 07-test-plan owner.

## 3: no route edits an issued DO (`AT_FR_26_a`, `AT_FR_99_a`)

- Observed: after `POST /v1/dos` (201) and approve (200), the edit (the same trades and vault again
  under a new key) answers `409 {"code":"SERIES_CONFLICT","code_num":2007,"detail":"INVOICE_STATE: DO invoice is already linked to another DO","fields":[{"path":"invoice_no","rule":"do_invoice_conflict"}],...}`.
  The tests expect 200/201 with the same doc at version N+1 (and numbers `77-R1`, `77-R2`).
- Cause: `PgDoService::pack` always calls `DoIssuer::pack` (`crates/toolaah-do/src/pg/service.rs:102`),
  which packs a new DO and finds the invoice already linked. The edit, `DoIssuer::reissue`
  (`crates/toolaah-do/src/issue/mod.rs:306`), burns the number and gives `-Rk`, but no route calls it:
  the router has only `POST /dos` and `POST /dos/{id}/approve` (`crates/toolaah-api/src/routes/do.rs:43-44`)
  and `contracts/openapi/paths/do.yaml` has no edit operation.
- Steps before the edit pass on the real boot: DO 201, approve 200, file 200 (`AT_FR_26_a`); DO 201,
  approve 200 and number `77` from invoice `GST/26-27/77` under `{inv_no}` (`AT_FR_99_a`).
- Suggested owner: M00 contract + M16 DO edit route (FR-26, FR-99), new CR.

## 4: no duplicate bar can exist for same-distinct to resolve (`wire_stock_alloc`)

- Observed: `POST /v1/bars/{id}/same-distinct` with `{"bars":[{"bar_no":"B-1A",...}]}` on the received
  bar answers `422 {"code":"VALIDATION","code_num":1001,"detail":"no_duplicate","fields":[{"path":"bars","rule":"no_duplicate"}],...}`.
  The test expects 200.
- Cause: `DupBarService::dup_bar` needs another bar with the same FR-102 key (supplier, `brand_norm`,
  `bar_no`) and is `no_duplicate` without one (`crates/toolaah-stock/src/dup_bar/mod.rs:122-130`). But
  `bar_dup_key_uq` (`contracts/sql/0007_bar_brand.sql:19`) is unique on that key `where distinct_of is
  null`, so a second such bar can never be stored: a probe that received a gold bar `B-1A` of the same
  supplier and brand first got `500 {"code":"INTERNAL","code_num":9001,"detail":"db: error returned from
  database: duplicate key value violates unique constraint \"bar_dup_key_uq\" ..."}` from
  `POST /v1/receipts` (the bar insert, `crates/toolaah-stock/src/pg/receipt.rs:146-158`; the 23505 is
  not mapped, and the detail leaks the database message). The probe was removed again; the test is as
  ported. FR-102 (flag a duplicate bar, then mark it distinct) cannot be reached through the routes.
- Steps before it pass on the real boot: receipt 200, `PATCH` 200 with a new `ETag`, missing `If-Match`
  428/1006, stale `If-Match` 409/2001 with `version` and `bar_no` unchanged (read by SQL).
- Suggested owner: M10 `StockService` FR-102 (receipt of a duplicate key, the 23505 mapping) with the
  0007 index owner, new CR.

## Decisions under the spec's assumptions

- **A2 (contract-shaped inputs).** `at_fr_22_a`'s impact `patch` is a `TradePatch` (`{"qty": 30.0100 kg}`)
  instead of a bar-weight patch. `POST /v1/dos` carries `collector` and a matching `authority_letter`.
  Hard-coded ids are the seeded ids. `same-distinct` keeps its body; defect 4 says why no precondition
  can make it 200.
- **A3 (30.0100 kg bars).** Every bar that is later allotted is received at 300_100 e4 kg (U2.00q
  defects.md row 6). The `at_fr_15_a` tolerance cases keep their exact values. The `at_fr_22_a` bar
  edit keeps its +0.0100 kg step (300_100 -> 300_200).
- **A4 (manual upload).** The same empty zip is sent. Only `wire_stock_alloc` uploads it, and that test
  stops at defect 4 first, so the `path_b` answer to it is not observed in this CR.
