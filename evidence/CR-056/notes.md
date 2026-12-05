# CR-056 notes for the merger

These items touch files outside CR-056's owned paths, so they are recorded here, not edited.

## U2.54 defect status
- **(g) closed for the adapter.** `toolaah_read::pg::PgReportStore` / `PgReportTx` implement
  `pending_delivery::ReportStore` / `ReportTx` on Postgres (feature `postgres`): `BEGIN_SQL` then
  `STATEMENT_TIMEOUT_SQL` after `BEGIN`, SQLSTATE 57014 to `StoreError::StatementTimeout`,
  rollback on drop. The rest of (g), the FR-2 `ReportAudit` and `DenialAudit` sinks, stays open.
- **(b) open.** Route mount and the `toolaah-core-bin` -> `toolaah-read` dependency / seam impl.
- **(c) open.** The `ActorResolver` adapter over `toolaah_party::jid_lookup`.
- **(d) open.** WhatsApp wiring (`wire/wa.rs` call, M22 rendering).

## Stale doc comment
The doc comment in `crates/toolaah-read/src/pending_delivery/mod.rs` that says the adapter
"belong to the wave integrator" (line 9) is stale now that `toolaah_read::pg` provides it. Whoever next
owns that file should update it to point at `crates/toolaah-read/src/pg/`.

## Live tests
`crates/toolaah-read/tests/pg/` needs `TOOLAAH_TEST_DB_URL` (the `compose.test.yml` `db` profile)
and the app password in `PGPASSWORD` (from `tests/.secrets/pg_app_password`); without the URL each
test prints `SKIP pg: TOOLAAH_TEST_DB_URL unset` and passes. See `linux.log` / `windows.log` for
whether they ran.
