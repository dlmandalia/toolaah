# CR-085 defects: M06 Units snapshot loader

Base: origin/main fac604f2. Issue #676 (critical path for U2.00q #617, PR #672).

## Closed

| # | Was (evidence/U2.00q/defects.md on PR #672) | Now | Pinned by |
|---|---|---|---|
| D-1 | No `Units` loader on main: core-bin builds an empty `CommodityUnits` snapshot, so `PgExtraShortStore::lock_trade` (and allotment `impact` / `path_b`) fail with `NOT_FOUND "commodity not found"` before any leg logic. | `toolaah_commodity::pg::PgUnits` (feature `postgres`). `PgUnits::new(pool)` is not async and runs no query. `PgUnits::load().await` reads `unit` (`order by unit_code`) and `commodity` (`order by id`, the `PgReceiptStore` column list and row mapping) once, builds the snapshot with `CommodityUnits::new(units, commodities, vec![])` and keeps it (first store wins; the lock is never held across `.await`). `convert` and `commodity` delegate to that snapshot, so results and errors match `CommodityUnits`. A failed load is not kept. | `pg::load_matches_seed_snapshot`, `pg::loaded_snapshot_resolves_base_unit`, `pg::new_opens_no_connection`, `pg::new_runs_no_query_unreachable`, `pg::load_failure_is_retried`, `pg::second_load_is_noop`, `pg::port_contract_arc_dyn_units` |

## Choices to confirm

- Before a successful `load`, `convert` and `commodity` return `BUSY` 3004 `"units not loaded yet; retry"`
  (as `LazyPgStockService::tolerance`), never `NOT_FOUND`. They run no query and never block on
  async work.
- No rate bases: no column holds them yet (pending the M00 CR in `evidence/U1.9/defects.md`), so
  the loaded snapshot has none and `value_at_rate` returns `VALIDATION "no rate basis for commodity"`.
- Inactive commodities are loaded too, as `PgReceiptStore::load` does.
- A non-positive `unit.to_gram` is `INTERNAL`; a `CommodityUnits::new` validation error is returned
  unchanged. Both are unreachable on migrated data (keys and foreign keys).
- The snapshot is read once; a changed `unit` or `commodity` row needs a restart.

## Still open

| # | Gap | Owner |
|---|---|---|
| wiring | core-bin must call `PgUnits::load().await` once at start-up, outside `wire` (no wire-time query), and pass the `PgUnits` into `PgAllocService::new` and `PgExtraShortStore::new` in `src/wire/{stock_alloc,docs}.rs`. | U2.00q, PR #672 |
| tests | The commodity pg tests are not in `factory/checks.sh` (protected); their output is in `linux.log` and `windows.log`. | factory owner |
