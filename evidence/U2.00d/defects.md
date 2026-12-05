# U2.00d defects and gaps

Found while building the M12 Postgres stores and `PgAllocService` (`crates/toolaah-alloc/src/pg/`).
None of them is fixed here: each fix is outside this unit's owned paths or is out of scope.

| # | Gap | What U2.00d does | Owner |
|---|---|---|---|
| 1 | No `reallot_state` column exists (`contracts/sql/0003`; spec R7). | `PgReallotStore::snapshot` derives it read-only from the outbox: `PENDING` while a `kind = 'reallot'` row in `NEW`/`CLAIMED` has `(payload->>'trade_id')::bigint = trade.id` and `(payload->>'version')::int >= trade.version`, else `DONE`. `apply` bumps `trade.version`, so the state reads `DONE` in the same commit. | M00 contracts (a column needs a migration) |
| 2 | Stale doc comments: `src/commit/store.rs` ("The SQL implementation is U2.05; this crate ships none") and `src/commit/mod.rs` ("U2.05 owns the SQL implementation; this crate ships none"). The SQL implementation now ships in `src/pg/`. | Left unchanged (spec "Out of scope"). | M12 owner, next edit of `commit/**` |
| 3 | M11 pin contract and the `SolveInput` doc disagree. `SolveInput::bars` is documented as "Free bars", but `toolaah-alloc-engine` `pins::split_pins` keeps a pin only when its bar is also in `bars` (`is_valid`: the bar must appear once with weight > 0). With pinned bars left out of `bars`, the real solver drops every pin and allots past the trade's qty. | Both snapshots put the pinned bars in `SolveInput::bars` as well as in `pins` (commit: one `BarMeta` per free and pinned bar, as the trait asks; re-allot: pinned bars are also in the read set). If M11 still drops a pin (for example an unpriced trade), it may give that bar to another trade; commit then fails with `BAR_ALLOCATED` and writes nothing. | M00 ports doc / M11 (state which bars `pins` need) |
| 4 | Commit does not bump `trade.version` when it inserts allocations, so the trade version alone cannot tell re-allot that a commit added a row to the trade after the snapshot. | `apply` locks the trade's live allocations and returns `Stale` (nothing written) when one of them is not in the read set. | none (noted for U2.00z and reviewers) |
| 5 | `PathBStore::save_pinned` names no code for a trade that no longer exists. | Returns `NOT_FOUND` (1003) when `trade FOR SHARE` finds no row, before any insert. | M12 trait doc |
| 6 | Free bars are not capped to the M11 limit (128; spec "Out of scope"). A commodity with more free bars gives `SolveErr::TooMany`, which `Committer`/`Reallot` map to `VALIDATION`. | Not truncated. | M12 (needs a ruling on which bars to offer) |
| 7 | The `trg_allocation_closed_short_2028` trigger raises P0001, which maps to `INTERNAL`, not a typed 2028 (spec "Out of scope": no new error codes). | Unmapped; the error detail carries only `SQLSTATE P0001`. | M00 error codes |
| 8 | `toolaah-alloc` has no dev-dependency on `toolaah-alloc-engine` or `toolaah-db` (`Cargo.toml` is out of scope). | The `pg` tests use a test-local greedy `AllocEngine` and a test-local `Db`/`Tx` over a sqlx txn (`tests/pg/support.rs`). The real `Solver` and `PgDb` are wired by U2.00z. | U2.00z |

## Notes

- Error details of database errors carry only the SQLSTATE (`db: SQLSTATE 23505`), never the server
  message, so no bound value (for example a Path B bar number) reaches an error.
- The `pg` tests load `0001`, `0002`, `0003`, `0005`, `0012`, `0209` and `0211` from
  `contracts/sql`. `0005` (`ask`) is needed because `0209` redefines `trade_delivery_v` over it.
- The `pg` test sessions set `synchronous_commit = off` (test connection options only): the shared
  test stack waits on its sync standby, and per-test schema setup otherwise took minutes under load.
  It does not change locking or visibility.
- The shared test Postgres restarted once (crash recovery, `server process exited with exit code 2`)
  during the first red run while several jobs ran DB tests at load average ~47. The red run in
  `red.log` is the clean rerun.
