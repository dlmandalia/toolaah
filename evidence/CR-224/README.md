# CR-224: core serves the Overview's position, desk and attention items

Issue #1027. `GET /v1/status` now starts with a gold `position`, a silver `position` and one
`desk` item; `GET /v1/pending` starts with the `rate_pending`, `delivery_ready` and
`stock_import` attention items. Everything is computed read-only from PostgreSQL; the existing
`v_trade_position` and `v_pending` rows follow, with their JSON unchanged.

Code: `crates/toolaah-read/src/status_sse/reader.rs` (summary items, status cursors),
`src/pg/status_store.rs` (summary SQL, clock), `src/views/read_views.rs` (attention items),
`src/views/cursor.rs` (pending cursors), `src/views/decimal.rs`, `src/pg/read_store.rs`
(attention SQL), `src/views/mem.rs`, and `crates/toolaah-core-bin/src/wire/read_metrics.rs`
(passes `deps.clock` to `PgStatusStore`). The same definitions are YAML comments under
`/status` and `/pending` in `contracts/openapi/paths/read.yaml`.

## Field definitions

"Non-void" means `NOT trade.void`. `today` is `Clock::today_ist()` (ADR-019; Asia/Kolkata,
UTC+05:30), taken from the `Deps` clock and bound as a SQL `date`. No new SQL uses `now()`,
`current_date` or the session time zone. Quantities are `bigint` at 1e-4 of the base unit and are
written as decimal strings: `[-]<|v| / 10000>.<|v| % 10000, 4 digits>`, integer arithmetic only,
no trimming (`0` -> `"0.0000"`, `12500` -> `"1.2500"`, `-1` -> `"-0.0001"`, `i64::MIN` ->
`"-922337203685477.5808"`).

| # | Item | Field | Source and definition |
|---|---|---|---|
| 1 | `position` (gold, then silver; exactly one each) | `kind` | `"position"`, the first field |
| 1 | | `commodity_code` | `commodity.code` (`'gold'` / `'silver'`) |
| 1 | | `unit_code` | `commodity.base_unit` (`g` / `kg` from 0001) |
| 1 | | `sales_nominal` | Σ `trade_delivery_v.pending` over non-void `sell` trades of that commodity; 0 with none |
| 1 | | `purchases_nominal` | Σ `trade_delivery_v.pending` over non-void `buy` trades of that commodity; 0 with none |
| 1 | | `remaining_nominal` | `sales_nominal + purchases_nominal` (undelivered quantity, spec Assumption 1) |
| 1 | | errors | Sums are `numeric` cast to `bigint` in SQL; a SQL overflow or a Rust `checked_add` overflow is `INTERNAL`; a missing gold or silver `commodity` row is `INTERNAL`, never a zero item |
| 2 | `desk` (exactly one) | `kind` | `"desk"`, the first field |
| 2 | | `sales_count` | non-void `sell` trades with `trade_day = today` |
| 2 | | `purchases_count` | non-void `buy` trades with `trade_day = today` |
| 2 | | `awaiting_receipt_count` | non-void `sell` trades with at least one `allocation` in `state IN ('COMMITTED','BILLED')` and `delivery_date <= today`, counted once per trade (spec Assumption 2) |
| 2 | | payments | no `manual_receipts_paise` or any other payment field |
| 3 | `rate_pending` (at most one) | `booking_count` | non-void trades with `price_state = 'OPEN_UNPRICED'`; no item when 0 |
| 4 | `delivery_ready` (one per trade, by `trade.id`) | selection | non-void `sell` trades with `trade_delivery_v.unallocated > 0`, `pending > 0` and `NOT closed_short` |
| 4 | | `delivery_ref` | `trade.ref` |
| 4 | | `party_name` | `party.display_name` of `trade.counterparty_id` |
| 4 | | `detail` | `"<unallocated as decimal> <commodity.base_unit> <commodity.code>"`, e.g. `"30.0000 kg silver"` |
| 5 | `stock_import` (at most one) | `import_count` | `sheet_old_excess_note` rows with `cleared = false`; no item when 0 |
| 5 | | `detail` | `"Old-sheet excess notes to clear"`; when an uncleared note has a non-blank `commodity`, then `": "` and the distinct trimmed (Rust `str::trim`) non-blank values, sorted ascending (byte order), joined with `" / "` |

All new SQL is static, read-only, runs under `BEGIN_SQL` (READ ONLY, REPEATABLE READ) on the
existing read pool, and reads only `trade`, `trade_delivery_v`, `allocation`, `commodity`,
`party` and `sheet_old_excess_note`. Gold, silver and desk come from one transaction; the four
attention statements from another. Failures map to `INTERNAL` "database error".

## Order and cursors

- `/v1/status`: gold position, silver position, desk, then the `v_trade_position` rows by
  `trade_id`. `o:1`, `o:2`, `o:3` = after the n-th summary item; `p<trade_id>` = after that trade
  row, summary done (unchanged). The summary is read only when a page starts in it (no cursor or
  an `o:n` cursor).
- `/v1/pending`: `rate_pending` (if any), `delivery_ready` by trade id, `stock_import` (if any),
  then the `v_pending` rows by `trade_id`. `a:r` = after `rate_pending`; `a:d:<trade_id>` =
  after that `delivery_ready` item; `a:s` = after `stock_import`; `p:<trade_id>` = after that
  pending row, attention done (unchanged).
- Cursors decode strictly (canonical integers only, ids bound as SQL parameters). Every
  malformed or other-view cursor (`o:0`, `o:4`, `o:01`, `a:`, `a:x`, `a:d:`, `a:d:007`, `a:d:-0`,
  `a:r:1`, `p:o:1`, ...) is `VALIDATION` before any store read. `limit` stays 1 to 200, never
  clamped; `next_cursor` is `null` exactly when nothing follows.

## PG16 setup

- Image `postgres:16` (16.16), one throwaway container per run, unique name
  `cr224-pg-<pid>-<random hex>` with label `cr224=1`, published only on `127.0.0.1` with a host
  port Docker picks at run time (`-p 127.0.0.1::5432`). The URL (random password) lived in a
  0600 file outside the repo; it is never printed in the logs. The container was removed after
  the runs. No shared or live database was used.
- Each `overview_cr224` test builds a fresh schema with every `contracts/sql/*.sql` applied
  (`tests/pg/support.rs::test_db`). `overview_cr224_reads_as_toolaah_app` applies them to a fresh
  database instead (the 0014 grants name schema `public`), reads with `SET ROLE toolaah_app` on
  every pooled session, and drops the database.
- The business day comes from `support::FixedClock`: `2027-01-01T18:29:59Z` (still 2027-01-01
  IST) and `2027-01-01T18:30:00Z` (2027-01-02 IST).

## Commands and logs

| Log | Command |
|---|---|
| `before.log` | Run 1: `TOOLAAH_REQUIRE_PG=1 TOOLAAH_TEST_DB_URL=<url> cargo test -p toolaah-read --features postgres --test overview_cr224` in a temporary worktree of the unchanged `origin/main` with only `tests/overview_cr224/` and `tests/pg/support.rs` copied in: it does not compile (`PgStatusStore::new` takes no clock). Run 2: the same with `read()` adapted to the base constructor (diff in the log): 9 of 9 tests fail on their assertions. |
| `after.log` | The same command on this branch: 9 passed, 0 failed, no `SKIP pg` line. |
| `responses/*.json` | `CR224_CAPTURE_DIR=evidence/CR-224/responses TOOLAAH_REQUIRE_PG=1 TOOLAAH_TEST_DB_URL=<url> cargo test -p toolaah-read --features postgres --test overview_cr224 overview_cr224_capture_responses`: the `{items, next_cursor}` bodies of `status` and `pending` at `limit=200` from the Pg-backed `ReadViews`, on the empty database (`empty-*`) and on the seeded fixture with the clock at 2027-01-02 IST (`seeded-*`). |
| `check-parse.log` | `node evidence/CR-224/check-parse.mjs` (Node 22 type stripping): `parsePage` and `parseOverview` of `toolaah-ui/src/screens/overview/parse.ts` on every pair; one OK line per pair. It first fails if a captured desk item has `manual_receipts_paise`, then adds `"manual_receipts_paise": "0"` to a copy of the desk item in the parser input only (transitional until #1021). |

Also run on this branch against the same PG16: `cargo test -p toolaah-read` (unit tests: the
decimal formatter, the new cursor forms and rejections) and `cargo test -p toolaah-read
--features postgres --test pg --test status_sse --test views` with `TOOLAAH_REQUIRE_PG=1`.

## Host

Linux 6.6.87.2-microsoft-standard-WSL2 x86_64 (WSL2 on the Windows PC, which counts as the Windows
host), rustc 1.100.0, Node v22.22.2, Docker `postgres:16`.

## Notes

- `toolaah-ui/README.md` § Overview still says "**Every field below is not yet served by core**".
  That line is now stale for every field except `manual_receipts_paise`; `toolaah-ui/**` is out of
  scope here, so the line is recorded here for #1021 / the UI owner.
- `crates/toolaah-core-bin/tests/wire_read_mount.rs::read_routes_answer_from_db` (run by CI
  `rust-pg-all` with `--include-ignored`) built a partial schema without
  `trade_delivery_v.closed_short` (0209) and `sheet_old_excess_note` (0232), so `/v1/pending` was
  500 there. Per the ADR-052 addendum of 2027-01-02 (#1027) its `SQL` list now adds `0005_ask.sql`
  (0209 reads `ask`) and `0209_trade_delivery_closed_short.sql`, and `0232_sheet_import.sql` is
  applied through the existing grant-line stripping (`VIEWS`), so no role is needed. Every
  assertion is kept. `wire_read.rs` is unchanged; it stays ignored and skipped in CI.

## Round 2 logs

| Log | Command |
|---|---|
| `r2-wire-read-mount.log` | `TOOLAAH_REQUIRE_PG=1 TOOLAAH_TEST_DB_URL=<url> cargo test -p toolaah-core-bin --test wire_read_mount -- --include-ignored` on a fresh `postgres:16` with no `toolaah_*` roles: 4 passed, 0 failed. |
| `r2-after.log` | `TOOLAAH_REQUIRE_PG=1 TOOLAAH_TEST_DB_URL=<url> cargo test -p toolaah-read --features postgres --test overview_cr224 --test pg --test status_sse --test views` on the same PG16: 9, 23, 23 and 9 passed, 0 failed. |
