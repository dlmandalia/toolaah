# U2.00e defects

Gaps found while building the M13 Postgres `ExcessStore`. None is fixed here: each is outside
this unit's owned paths or needs a migration, which the issue rules out.

1. **No unique (partial) index on `excess_entry.reverses_id`** (contracts/sql/0003). The database
   itself does not forbid two reversals of one entry. The guard is the `get ... FOR UPDATE` row
   lock in `PgExcessStore` plus the `is_reversed` check in `ExcessLedgerService::reverse`
   (covered by `pg::concurrent_double_reversal_one_wins`). A
   `UNIQUE (reverses_id) WHERE reverses_id IS NOT NULL` index would make it a database rule; it
   needs a migration.
2. **No index on `excess_entry.reverses_id`.** `is_reversed` runs
   `SELECT 1::bigint FROM excess_entry WHERE reverses_id = $1 LIMIT 1`, a sequential scan that
   grows with the table and will drift from the M13 p99 of 8 ms (04-lld/01-budgets-core). Needs a
   migration (the unique partial index of item 1 would cover it).
3. **Stale doc comments.** `src/excess/store.rs` ("The Postgres impl belongs to a later unit") and
   `src/excess/mod.rs` ("its Postgres impl belongs to a later unit") are now out of date; the impl
   is `src/pg/`. Both files are outside this unit's paths.
4. **`cargo::unused_dependencies` warns on `sqlx` with `--features postgres`.** U2.00p made `sqlx`
   an optional normal dependency enabled by `postgres`, but the store goes only through the `Tx`
   port, so the library never names `sqlx`; only `tests/pg` uses it. The manifest lint is a
   warning (clippy `-D warnings` still exits 0). Moving `sqlx` to a dev-dependency, or leaving the
   feature empty, is a `Cargo.toml` change (U2.00p's file).
5. **`get` costs six statements.** `Tx` has only `fetch_i64` (column 0 of the first row), so `get`
   locks the row and then reads one column per statement. A row fetch on the `Tx` port would make
   it one `SELECT ... FOR UPDATE`; that is a port change, out of scope.
6. **FK violations surface as `INTERNAL`.** An `insert` with an unknown `alloc_id`,
   `legal_entity_id` or `commodity_id` fails with 23503, which `toolaah-db` maps to `INTERNAL`.
   A typed code would need a new error code (ruled out).
