# m21_handoff_bench (CR-194, M21)

The three M21 handoff p99 budgets (`04-lld/06-delta-v032-budgets.md` §1-§3) and the C-N1 / U0.13
real-DB `msg_claim -> outbox` lock-order test (`contracts/sql/lock_order.txt`, `0020`) on
PostgreSQL 16. Every measured and asserted statement runs on `toolaah_app` pools (asserted once per
pool: `current_user = session_user = 'toolaah_app'`, not a superuser). Only seed rows and the
`pg_locks` / `pg_stat_activity` monitor use the owner role.

Server, variable and teardown are as in `../raw_sql_query_escalate/README.md`: PostgreSQL 16,
`TOOLAAH_TEST_PG_URL` (a role that may CREATE and DROP DATABASE), `toolaah_app` by trust auth, one
`toolaah_cr194_*` database per test with every `contracts/sql/*.sql` applied in filename order,
dropped `WITH (FORCE)` even on panic. When `TOOLAAH_TEST_PG_URL` is unset or empty the tests read
`TOOLAAH_TEST_DB_URL` instead. With both unset every test fails, naming the variable (no skip).

`gate_close_20` needs `track_commit_timestamp=on` on the server: commit order of the handoffs
against the close comes from `pg_xact_commit_timestamp(xmin)`. With it off the test panics and
says so.

## Run

The target builds only with `--features pg-tests`, and every test is `#[ignore]`, so
`cargo test --workspace` and `factory/checks.sh` run none of them. They run in the default debug
profile.

The tests serialize themselves (CR-223): `harness::run` holds the static
`SERIAL: tokio::sync::Mutex<()>` for each test's whole run, from `CREATE DATABASE` to the `DROP`,
so no bench is timed while another test of this binary runs, is set up or is torn down. The
default-thread run (`rust-pg-all` in `.github/workflows/ci.yml` passes no `--test-threads`) is
therefore supported and gives the same numbers as `--test-threads=1`. `run` fails a test with
`another m21_handoff_bench test is running` if it ever finds another test inside `run`, so a test
that bypasses `SERIAL` fails under default threads. Run in parallel, the tests tripled the bench
p99s and pushed them over their caps (`evidence/CR-223/README.md`).

Linux (bash):

```
export TOOLAAH_TEST_PG_URL=postgres://postgres@127.0.0.1:58194/postgres
cargo test -p toolaah-outbox --locked --features pg-tests --test m21_handoff_bench -- --include-ignored --nocapture
```

Windows (pwsh):

```
$env:TOOLAAH_TEST_PG_URL = "postgres://postgres@127.0.0.1:58194/postgres"
cargo test -p toolaah-outbox --locked --features pg-tests --test m21_handoff_bench -- --include-ignored --nocapture
```

`--test-threads=1` still works too.
`evidence/CR-223/run.sh` runs the target several times on a throwaway `postgres:16` pinned to 4
CPUs with the test process. `evidence/CR-194/run.sh` starts a throwaway `postgres:16` container with
`-c track_commit_timestamp=on`, runs the command above and writes `summary.json` and
`pg_locks.txt`.

## Tests

Each budget test takes 20 warm-up samples, then 200 timed samples, times them with
`std::time::Instant`, and prints one `CR194-RESULT {json}` line (`name`, `n`, `p50_ms`, `p95_ms`,
`p99_ms`, `max_ms`, `failures`, `cap_ms`, `pass`, `span`; nearest-rank percentiles, ms with 2
decimals). It fails when any sample failed (an error or a wrong outcome) or p99 is over the cap.

| Test | Timed span (the statements and calls inside it) | Cap | Samples |
|---|---|---|---|
| `bench::t5_t6` | From the enqueue `COMMIT` returning (one `wa_file` row staged by `Queue::enqueue` on a `TestTx` of its own `toolaah_app` connection), through the post-commit `Queue::notifier().notify_one()`, to the worker's `Queue::next_batch` returning a batch that holds the row: the `expire_leases` txn and the `CLAIM` txn on the 2-connection `PgOutboxStore` pool. | p99 <= 50 ms | 20 + 200 |
| `bench::t6_release` | One `Handoff::handoff(id)` call, from just before it to its return: `Db::tx` acquire from the 2-connection pool + `SET LOCAL lock_timeout = '1s'`, `read_row`, `msg_claim` FOR SHARE, outbox FOR UPDATE SKIP LOCKED, `allowlist_version`, classify, `SET dest_class`, `outbound_gate` FOR SHARE + `GATE_OPEN`, `SET CLAIMED`, `COMMIT`. Asserts `Handed`, `CLAIMED` and `gate_version` = the open `ver`. | p99 <= 55 ms | 20 + 200 |
| `bench::gate_close_20` | The close txn on its own `toolaah_app` connection, from `BEGIN` to the `COMMIT` return: `deps_prod.rs` `CURRENT_VERSION` (`... ORDER BY ver DESC LIMIT 1 FOR UPDATE`, which waits for the 20 handoffs holding the gate FOR SHARE to commit) and `INSERT` of `ver + 1` with `{"state":"CLOSED",...}`. 20 handoffs (the `t6_release` stack on a 22-connection pool) are held after their gate FOR SHARE read and released as soon as `pg_stat_activity` shows the close waiting on a lock; one late handoff starts then. Asserts per sample that no handoff whose COMMIT is after the close COMMIT is `CLAIMED` with the pre-close `gate_version`. | p99 <= 100 ms | 20 + 200 |
| `lock_order::lock_order_forward_pg_locks` | Not timed. One handoff txn driven step by step: unlocked `read_row`, `PgHandoffStore::share_claim`, `PgHandoffStore::lock_new`. `pg_locks` after `share_claim`: `RowShareLock` on `msg_claim`, no `RowShareLock` / `RowExclusiveLock` on `outbox`; after `lock_new`: both. Prints both snapshots. | - | 1 txn |
| `lock_order::lock_order_forward_contention` | Not timed. 8 concurrent workers per round (4 `Handoff::handoff`, 4 save-shaped writers: `msg_claim` UPDATE, then `Queue::holding_done` on the same outbox row) on 4 shared claim keys, 30 rounds. Even rounds start all 8 together; odd rounds hold the handoffs after their gate read until the writers wait behind them. 0 `40P01`, 0 `55P03`; every txn commits or the handoff is `Skipped`. | - | 240 txns |
| `lock_order::lock_order_inverted` | Not timed. Outbox FOR UPDATE then `msg_claim` FOR SHARE, raced against a save-shaped writer (`msg_claim` UPDATE, then the same outbox row UPDATE) with a step barrier after the first locks. Every run ends with `40P01` or `55P03` and never both commit. Prints one `pg_locks` snapshot of both backends while both wait. | - | 20 runs |

## DO pack and CR-072 D2

The timed handoffs are FR-118 DO-pack rows: `wa_file` rows to the DM `919800000001@s.whatsapp.net`
with a `msg_claim` key, read with `do_pack = true`, so the gated path locks only the global gate
FOR SHARE and no `party_send_switch` row. `party_send_switch` has SELECT only for `toolaah_app`
(`0219`), and PostgreSQL needs UPDATE for `FOR SHARE`, so the per-party switch path fails `42501`
as `toolaah_app` (`evidence/CR-072/defects.md` D2). The grant is outside this CR.

`PgHandoffStore::read_row` and `load_allowlist` always return `INTERNAL`
(`evidence/U2.00j/defects.md` (b)), so the test-side `BenchStore` implements those two as plain
bound-parameter reads and delegates every other method to `PgHandoffStore`. The handoff `Ledger`
fails the test if called, except that a `gate_close_20` late handoff that reads the closed gate
may hold its row (`outbox.held`); that event is taken and not written.
