# CR-117 defects: decisions and follow-ups for the merger (2026-12-10)

CR-117 (#741) adds `PgDb::writes()` in `crates/toolaah-db/src/db/pool.rs` (the writes class, next to
`reads()` and `outbox()`; `DbConfig`, `begin_with`, `acquire_writes` and `quorum_check` unchanged) and
builds two core-bin slots from it: `PgPartyService` (the `PartyService` slot, `wire/trades.rs`) and the
`PgStorage` behind `DocStoreImpl` (the `DocStore` slot, `wire/docs.rs`). Both module docs now name the
writes pool. `crates/toolaah-core-bin/tests/pg_writes_class.rs` makes a party create and a `DocStore`
`file` call on a fresh schema and asserts the writes class opened a connection and the reads class
none; `pg_slots.rs` `pg_slots_set_with_no_io` also asserts no writes connection at wire time. Linux
evidence is in `linux.log`; the red run before the wire change is in `red.log`.

## D1: closes evidence/U2.00z/defects.md D1 for `PartyService` and `DocStore`

`PgDb` now exposes its writes pool, so `PartyService` and `DocStore` writes run on the writes class
(8 connections, 04-lld/02-w2-core-bin.md §1 step 4) instead of the reads class (6). This is the fix
U2.00z D1 names, for those two slots only. `evidence/U2.00z/defects.md` is not edited here (outside
the owned paths); the merger may mark D1 closed for these two slots.

## D2: the two services share the 8 writes connections with `Db::tx()`; still no quorum pre-check

`PgPartyService` and `PgStorage` take the pool and run their own `pool.begin()` txns. They now draw on
the same 8 writes connections as `Db::tx()` (`begin_with`), so a burst of party or doc writes competes
with `Db::tx()` callers for that class. They still do not go through `begin_with`, so they skip its
deadline and quorum pre-check, as they did on the reads pool. Unchanged behaviour, not fixed here:
routing them through `Db::tx()` or adding the pre-check is out of scope (owner: a follow-up CR, not
filed).

## D3: evidence/U2.00q/remaining.md line 37 is now only partly open

The "Pool class of the U2.00z/U2.00q slots" row stays open for every other Postgres slot still on
`reads()`: `Idem` (`PgClaimStore`) and `TradeService` (`PgTrade`) in `wire/trades.rs`; `DoService`
(`PgDoService`) and its asks store (`PgAskStore`) in `wire/docs.rs`; `StockService` and
`AllocService` in `wire/stock_alloc.rs`; the pending-delivery report store (`PgReportStore`) in
`wire/pending_delivery.rs`. (`DeliveryService`, listed with these in the spec, is `PgDelivery` over
`Deps.db`, i.e. `Db::tx()`, and `PgExtraShortStore` holds no pool; neither takes `reads()`.) Only
`PartyService` and `DocStore` moved. The row is not edited here
(outside the owned paths); the merger or U2.00q updates it. Whether the partial row still blocks G7 is
a human call.

## D4: the issue's owned path `wire/mod.rs` was wrong

The issue lists `crates/toolaah-core-bin/src/wire/mod.rs` ("the two slot lines only"). `wire/mod.rs`
is an `include!` stub with no slot lines; the lines are in `wire/trades.rs` (`PartyService`) and
`wire/docs.rs` (`DocStore`). The spec moved the change there; `wire/mod.rs` is untouched.

## D5: `cargo test -p toolaah-db` with a test DB needs the sync standby

With `TOOLAAH_TEST_DB_URL` on the local trust-auth postgres:16 container, `db::at_nfr_8_a`,
`db::at_nfr_18_a` and `db::db_errors_typed_zero_writes` fail with `QuorumLost` (no sync standby `vps`;
the compose.test.yml pair was not running). They fail the same way on the base `pool.rs` (`linux.log`)
and none calls `writes()`. `factory/checks.sh` does not export `TOOLAAH_TEST_DB_URL`, so the gate runs
them as `SKIP db`; the same is true of `pg_writes_class`, whose DB run is in `linux.log`.

## Test-file edits for human-land (`crates/*/tests/`)

- New `crates/toolaah-core-bin/tests/pg_writes_class.rs` (DB-backed, `SKIP db` without a test DB).
- `crates/toolaah-core-bin/tests/pg_slots.rs`: one line, `pg.writes().size() == 0` at wire time.
