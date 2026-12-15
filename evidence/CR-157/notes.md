# CR-157 (D-637): Tx::fetch_text, trade create inside a given Tx, WA write-txn lock order

Issue #861 (ADR-049 rulings 1 to 3). Run logs: `linux.log` (`bash evidence/CR-157/run.sh linux`) and
`windows.log` (the same script launched from the Windows host into WSL2), against the
compose.test.yml `db` profile (127.0.0.1:55432, primary with its streaming sync standby `vps`).

## Port

`Tx::fetch_text` returns column 0 of the first row as `text`, or `None` for no row. Its default body
is `INTERNAL` ("Tx::fetch_text is implemented only by the database adapter"), so no other `Tx` impl
in the workspace needed an edit (`LedgerTx` and the test wrappers keep the default). `PgTx` runs it
through `usable()` and `track()` like `fetch_i64`; a NULL value or a non-text column is `INTERNAL`
and marks the txn failed, so the next statement and `commit` fail.

## Split decision

`toolaah_trade::create::create_in_tx` writes the trade on the caller's `Tx` and returns
`TxCreated { trade, event }`, where `event` is the `trade.create` `NewEvent` built as
`Writer::finish` builds it. It never commits and never touches `outbox` or `ledger_head`. The
caller then, on the same `Tx`:

1. adds its `outbox` rows;
2. calls `Ledger::append(tx, created.event)`;
3. sets the claim to DONE;
4. commits.

This is the only split that keeps `outbox` before `ledger_head` without a callback.

## Statement order

WA write txn: claim (`msg_claim`) -> `trade` (dup index) -> `series` -> `outbox` -> `ledger_head`
(event append) -> claim DONE -> COMMIT. Inside `create_in_tx`:

1. `pg_advisory_xact_lock(9, commodity*2+sell)` (the serial group; not a table in lock_order.txt);
2. `party.tds_rate_bp` (`fetch_i64`, no row lock); no row is `VALIDATION counterparty_id/unknown`;
3. `commodity.base_unit` (`fetch_text`, no row lock); no row is `VALIDATION commodity_id/unknown`,
   a mismatch `VALIDATION qty.unit_code/base_unit`;
4. next serial, `coalesce(max(serial),0)+1` for the group (no `series` row: trade serials are the
   advisory lock plus `max(serial)`, as on the REST path);
5. the trade INSERT, `ON CONFLICT (dup_key, dup_ord) WHERE source = 'wa' AND NOT void DO NOTHING
   RETURNING id`; no row is `DUPLICATE_HELD` with no statement error, so the `Tx` stays usable;
6. `ref` = `T-` plus the zero-padded id;
7. the after-image `to_jsonb(t)::text` (`fetch_text`).

`create_in_tx_wa_txn_statement_order` (tests/create) records this sequence on a fake `Tx` around a
claim, an outbox insert, a test ledger head update and the claim DONE, and checks the ranks of
the row-locking statements against `contracts/sql/lock_order.txt` (non-decreasing, claim DONE
excluded as a re-touch of the held claim row).

## Same row as REST

The `Tx` port binds only `bigint`, `text` and `boolean`, so the dup key is bound as lowercase hex
through `decode(.., 'hex')`, each nullable column as a `Bool` flag plus a value
(`CASE WHEN $k THEN $v END`) and dates through `make_date`. `pg_create_in_tx_same_row_as_rest`
compares the stored rows of a REST create and an in-tx create (every column except `id`, `ref`,
`serial`, `created_at`, `updated_at`), once with every nullable field set and once with all None.

## Files outside the issue's owned paths

`crates/toolaah-trade/Cargo.toml` (dev-dependency `toolaah-ledger` with `postgres`, for the real
`PgLedger` and `verify_chain`) and `Cargo.lock` (that one dependency line), as spec Requirement 15
asks. No `defects.md`: no other `Tx` impl had to change.
