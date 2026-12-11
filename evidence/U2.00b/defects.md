# U2.00b defects: what the M09 Postgres stores do not do

Spec: `factory/jobs/261-u2-00b-m09-postgres/spec.md` (issue #499, rescoped at intake). Each entry
is a gap on this base that U2.00b may not fix (owned paths are only `crates/toolaah-trade/src/pg/**`,
`crates/toolaah-trade/tests/pg/**` and `evidence/U2.00b/**`; no migration, no port change, no
new error code). Code: `crates/toolaah-trade/src/pg/`.

| # | Gap | Why it is not built here | What the code does instead | Owner |
|---|---|---|---|---|
| a | `CutStore` (`src/cut_qty/mod.rs`) has no Postgres impl. | Its impl must run `LOCK_ALLOCATIONS_SQL` and `REVERSE_ALLOCATIONS_SQL` unchanged on the caller's `Box<dyn Tx>`. The `Tx` port (`contracts/ports/src/service.rs`) has only `execute` (row count) and `fetch_i64` (column 0 of the first row), so it cannot return the several rows and columns `LOCK_ALLOCATIONS_SQL` reads; `Param` has only `I64` / `Text` / `Bool`, so it cannot bind the id array `REVERSE_ALLOCATIONS_SQL` takes. Different SQL is not allowed. | Nothing: no partial impl, no other SQL. `grep -rn "impl.*CutStore" crates/toolaah-trade/src/pg/` is empty. | M00 contracts (a `Tx` row-read + array param CR), then a follow-up unit |
| b | Part-fix storage. | There is no fix-line table in `contracts/sql/` (the `fix_cancel` module doc already says this needs a schema CR). | `write_fix` with `fully_priced = false` or `lines.len() != 1` returns `VALIDATION` `lines`/`part_fix_unsupported` before BEGIN, writing nothing. `read` reports `fixed_peti = 0`. A whole fix sets `mcx_paise` and `OPEN_PRICED`. | M00 schema CR + M09 |
| c | Part-cancel storage. | There is no cancelled-qty column on `trade`. | `write_cancel` with `plan.void = false` returns `RELEASED_LOCKED` (2005) before BEGIN. `read` reports `cancelled_qty = 0`. A whole cancel sets `void = true`. | M00 schema CR + M09 |
| d | Unwinding dependents on cancel. | Reversing allocations belongs to M12 and the document / note rows to their modules (M14, M16, M38); a store may not write other modules' rows. | `write_cancel` with a non-empty `plan.unwind` returns `VALIDATION` `id`/`has_dependents` before BEGIN. `read` lists live allocations (`state <> 'REVERSED'`), receipts and notes as dependents, so `FixCancel::cancel` hands them over and the cancel is refused. | M12, document modules (W2/W3) |
| e | No quorum pre-check, deadline `lock_timeout` or detached never-cancelled COMMIT. | Those live in `toolaah-db`'s `PgDb::begin_with` / `PgTx` (04-lld/00-contracts-db-ledger §3), which `toolaah-trade` cannot depend on, and `Db::tx()` returns a `Tx` that cannot read the multi-column trade rows or bind NULLs. | Each write takes a pooled connection, `BEGIN ISOLATION LEVEL READ COMMITTED`, and an awaited COMMIT; a COMMIT error is `HELD` (3006), never success. There is no `lock_timeout`, so a lock wait is bounded only by the server settings. | U2.00z, to resolve before wiring `PgTradeService` into core-bin |
| f | `reallot_state` has no column and no `reallot` outbox row is queued. | No column exists in sql/0003, and queuing re-allot work is outside this unit (spec "Out of scope"). | Written trades return `Pending`, trades from a plain read return `Done`. No outbox row. | M12 / U2.00z (reallot worker) |
| g | The trade serial uses an advisory lock, not a `series` row. | `series` (sql/0004) is keyed by (issuer, kind, fy) and has no (commodity, side) key. | `serial = coalesce(max(serial), 0) + 1` per (`commodity_id`, `side`) under `pg_advisory_xact_lock(9, commodity_id * 2 + is_sell)`, taken before any row lock; the same lock guards the new group on an `edit` / `side_fix` that changes side or commodity. No other code takes advisory locks. | M00 (if a `series` key is wanted) |
| h | No 40P01 retry-once. | The retry belongs to the transaction runner (00-contracts-db-ledger §3), not reachable here (see e). | 40P01 / 40001 map to `RETRY_EXHAUSTED` (3005) after one attempt. | U2.00z |
| i | Stale "integrator" notes in the M09 module docs. | `src/create/mod.rs`, `src/create/store.rs`, `src/total_more/mod.rs`, `src/total_more/service.rs` and `src/fix_cancel/mod.rs` still say the Postgres store / `impl TradeService` live "with the wave integrator" or "elsewhere". Those files are outside the owned paths. | The impls are in `src/pg/` (feature `postgres`); the docs are unchanged. | M09 doc follow-up (or U2.00z) |

## Notes

- `ref` is `'T-' || lpad(id::text, greatest(length(id::text), 4), '0')`, not the spec's literal
  `lpad(id::text, 4, '0')`: Postgres `lpad` cuts a longer string to the length, so id 12345 would
  become `T-1234` and collide with id 1234 on `ref`'s unique index. Ids up to 9999 give the same
  value as the spec.
- Note dependents: `note` has no `trade_id` column (the spec says `note.trade_id`); the `trade_id`
  FK in `0200_note.sql` is on `settlement`. Notes are found through `note.settlement_id ->
  settlement.trade_id`.
- `TotalMoreStore::insert` (`more`) takes `source` from the request ctx; a `System` source is
  `VALIDATION` `source`/`wa_or_ui` (the create rule, FR-1), since `trade.source` allows only
  `wa` / `ui`.
- `edit` / `side_fix` check a patched `counterparty_id` / `commodity_id` exists (`VALIDATION`) so a
  bad id is not an FK `INTERNAL`; a patch that is empty, or only the current side, returns the
  stored trade with no write and no event. No other rules (void, priced, delivered) are added.
