# invoice_g7_races (CR-198, G7 F-2)

PostgreSQL 16 checks of the v048 invoice txns: R14 (`04-lld/09-delta-v048-data.md` §3, `dest_jid`
one JID one class), the first-CURRENT and confirm x100 races and the `pg_locks` lock order
(`09-delta-v048-table.md` §4 rows 2, 3, 6 and 7), and the invoice benches
(`09-delta-v048-budgets.md` §1; driver `bench.rs`, runner `ops/bench/invoice/run.sh`).

Every attack, race txn, probed txn and measured txn runs on a connection logged in as
`toolaah_app` (asserted: `current_user = session_user = 'toolaah_app'`, not a superuser).
toolaah-docs has no PostgreSQL `InvoiceStore`, so `flow.rs` runs the real
`toolaah_docs::invoice::sql` constants itself, in the `plan.rs` order (`INGEST_PLAN`
`with_booking`, `FIRST_CURRENT_PLAN`, `CONFIRM_UI_PLAN` `sheet_not_posted`), taking the
`txn.rs` branches (`first_current`, `confirm`) and the toolaah-notes adjust step.

## Server

- PostgreSQL **16**, reachable from the test host.
- `TOOLAAH_TEST_PG_URL`: a `postgres://` URL for a role that may CREATE and DROP DATABASE and
  applies the migrations (a superuser on a throwaway cluster), pointing at an admin database such
  as `postgres`. The tests read nothing else (the bench also reads `CR198_BENCH_N`, the lock-order
  tests `CR198_PG_LOCKS_OUT`).
- `toolaah_app` must be able to log in from the test host **without a password** (trust auth). The
  role comes from `contracts/sql/0014_grants_roles.sql`; the tests never alter roles, grants,
  passwords or `pg_hba.conf`.
- If the variable is unset or empty, or the server cannot be reached, every test fails with a
  message naming `TOOLAAH_TEST_PG_URL`. Nothing skips.

A throwaway cluster, for example:

```
docker run -d --rm --name cr198-pg16 -p 127.0.0.1:9480:5432 -e POSTGRES_HOST_AUTH_METHOD=trust \
  postgres:16
```

## Run

The tests are `#[ignore]`d (reason: needs PostgreSQL), so `cargo test --workspace` lists them as
ignored. The crate's PostgreSQL client (sqlx) is behind its `postgres` feature; without it the
target compiles one ignored test that fails when run, naming the feature and the variable.

Linux (bash):

```
export TOOLAAH_TEST_PG_URL=postgres://postgres@127.0.0.1:9480/postgres
cargo test -p toolaah-docs --features postgres --test invoice_g7_races -- invoice_g7_races --include-ignored --nocapture
bash ops/bench/invoice/run.sh /tmp/cr198
```

Windows (pwsh):

```
$env:TOOLAAH_TEST_PG_URL = "postgres://postgres@127.0.0.1:9480/postgres"
cargo test -p toolaah-docs --features postgres --test invoice_g7_races -- invoice_g7_races --include-ignored --nocapture
cargo test -p toolaah-docs --features postgres --test invoice_g7_races -- invoice_g7_bench --include-ignored --nocapture --test-threads=1
```

Every R14, race and lock-order test path carries `invoice_g7_races`, so `-- invoice_g7_races`
selects exactly those. The bench path is `invoice_g7_bench::bench_invoice_txns`.

## What each test does

1. Creates its own database `toolaah_cr198_<pid>_<rule>_<n>` on the URL's connection.
2. Applies every `contracts/sql/*.sql` in filename order on that (owner) connection. A file that
   creates or alters roles (`0014`, `0110`) is applied under `pg_advisory_lock` on the admin
   database, so parallel tests and other runs never race on those cluster-wide roles.
3. Seeds fixtures on the owner connection (triggers still fire), then runs as `toolaah_app`.
4. Drops the database with `DROP DATABASE … WITH (FORCE)` whether the test passed or panicked.

The races: each round seeds fresh rows, then two `toolaah_app` connections BEGIN and run their
plan prefix, meet at a `tokio::sync::Barrier`, each read `clock_timestamp()`, meet again (so both
reads come before either contended statement) and run the contended statements concurrently.
Each reads `clock_timestamp()` again just before COMMIT or ROLLBACK; a round is overlapped when
the two intervals intersect. No `sleep`. Every round runs and is checked; the test prints
`invoice_g7_races <suite> rounds=100 overlapped=<k> violations=<v> winners=<a>/<b>` and passes only
with `overlapped=100 violations=0`.

The lock-order tests run the plan on one `toolaah_app` txn, held open; after each statement an
owner connection reads that backend's relation locks from `pg_locks` (joined to `pg_class`,
`relkind = 'r'`, `RowShareLock` or stronger). Tables are recorded the first time they appear, with
the row ids the step returned (`invoice` from `INVOICE_LOCK_PAIR` / `INVOICE_LOCK_RECEIVED`,
`note` from `NOTE_LOCK_BY_REF`, `trade`, `settlement`, `invoice_adjust` from their statements,
`ledger_head` 1); `0` marks a relation lock with no row id returned (`invoice_bind_prompt` is keyed
by a text token, the outbox INSERT has no RETURNING). The sequence must pass the
`check_lock_order` rule (reimplemented against `contracts/sql/lock_order.txt`). Raw snapshots go
to `$CR198_PG_LOCKS_OUT` (appended) when set, otherwise stdout.

| Test | What runs (as `toolaah_app`) | Expected |
|---|---|---|
| `r14_insert_same_jid_other_class` | INSERT `X` as `dipen_admin` (version 1) while `X` is `lks_group` | `23505 dest_jid_pkey` (0207 primary key) |
| `r14_move_other_class_row_onto_jid` | UPDATE `Y` (`dipen_admin`) to `jid = 'X'`, version + 1 | `P0001 toolaah:dest_jid_version` (0208 `trg_dest_jid_pin`) |
| `r14_one_class_after_both_attacks` | both attacks, then reads | both rejected; `X` one row, one class (`lks_group`); `Y` unchanged |
| `first_current_x100_party_booking` | 100 rounds, two RECEIVED on one party + booking, both first-CURRENT | one CURRENT, one chain root, other RECEIVED (`uq_inv_live_booking`); loser takes `unique_rollback`; overlapped 100, violations 0 |
| `first_current_x100_party_do` | the same on party + DO | the same on `uq_inv_live_do` |
| `confirm_x100` | 100 rounds, two confirms of the same (old CURRENT, new RECEIVED, token) pair | one confirm commits, the other replays (or rolls back); chain has one CURRENT (new), old SUPERSEDED, one `invoice_adjust` row; overlapped 100, violations 0 |
| `lock_order_confirm_supersede` | `CONFIRM_UI_PLAN` `sheet_not_posted` with one ISSUED DN; `old.id > new.id` | statements = plan path (no DO: no `DO_CURRENT_REV`); invoice ids ascending; `trade`, `invoice`, `invoice_bind_prompt`, `settlement`, `note`, `invoice_adjust`, `outbox`, `ledger_head` in `lock_order.txt` order |
| `lock_order_first_current` | `FIRST_CURRENT_PLAN` `savepoint_success` | statements = plan path; `(trade, t) (invoice, id) (ledger_head, 1)` |
| `invoice_g7_bench::bench_invoice_txns` | `ingest`, `first_current`, `confirm`, `confirm_dn_adjust`, each `CR198_BENCH_N` (default 200, minimum 200) times | `CR198_BENCH_JSON {...}` line; fails on any error or `n < 200`; an over-budget p99 is printed, not a failure |

`confirm_x100`, `lock_order_confirm_supersede` and the bench's `confirm` / `confirm_dn_adjust`
fail on the merged migrations: `toolaah_app` has SELECT and INSERT on `invoice_bind_prompt` but
`BIND_PROMPT_SHARE` is `FOR SHARE`, which needs UPDATE too, so it is `42501`. The tests keep
asserting the LLD behaviour; see `evidence/CR-198/defects.md` D1.
