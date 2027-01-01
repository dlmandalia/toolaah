# CR-215: core recovers by itself after a Postgres-only restart (issue #1010)

All runs on the WSL2 PC (Linux 6.6.87.2-microsoft-standard-WSL2, Docker with the containerd
image store), 2027-01-01. Logs are the full, unedited output. Every password is random per run
and none is in any log.

## What changed

- `crates/toolaah-db/src/db/mon.rs`: `MonConn`, the `toolaah_mon` connection. A connection-level
  error (I/O, TLS, protocol, worker crashed) drops it and the next call reopens it. Attempts back
  off on the `Clock` port: `RECONNECT_FIRST` 200 ms, doubling to `RECONNECT_CAP` 2 s, back to
  200 ms after a reconnect. A call inside the window returns `INTERNAL`
  `mon: reconnecting, next attempt in <ms> ms` without opening a socket.
- `crates/toolaah-core-bin/src/pg_conn.rs`: `PgConnector`/`PgMon` moved here from `app.rs`
  unchanged (feedback-1), then `PgMon` runs its three unchanged queries through `MonConn`.
- `crates/toolaah-core-bin/src/workers/ack_gate.rs`: one log line on the first failure, one per
  real reconnect attempt that fails, and one `replication read recovered after <ms> ms`. Poll
  periods, `fresh_at` and the readiness rule are unchanged.
- Pools: no code change. sqlx's default test-before-acquire already replaces dead idle
  connections; `pg_restart` proves it on all three pools. `pool.rs` documents it.

## 1. `pg_restart` (spec Requirement 8, AC 4, 5, 6)

`cargo test -p toolaah-core-bin --test pg_restart -- --nocapture`

| Run | Result | Log |
|---|---|---|
| Branch (fix), HEAD 9bc4cdab | 1 passed | [pg_restart-pass.log](pg_restart-pass.log) |
| `origin/main` de077895 + only `pg_restart.rs` copied in | 1 failed: `/readyz was not 200 again within 30 s of the primary accepting connections (statuses seen: [503])` | [pg_restart-base-fail.log](pg_restart-base-fail.log) |

On base, every `ack_gate` read after the restart fails with `Connection refused` / EOF on the one
old mon connection (67 lines in 44 s). With the fix, four `ack_gate` failure lines and one `recovered after 2588 ms` line cover the whole outage.

### Timing (passing run, from the `cr215:` line in pg_restart-pass.log)

| Event | UTC | Note |
|---|---|---|
| Primary stopped (`docker stop`) | 2027-01-01T11:20:23.611Z | core keeps running in the test process |
| `/readyz` 503 | 2027-01-01T11:20:24.388Z | 776 ms after the stop; 503 again when checked after the outage write |
| Write during the outage | between the two rows around it | `POST /v1/parties` 503, no row |
| Primary accepting connections again | 2027-01-01T11:20:26.086Z | `docker start`, then `pg_isready` |
| `/readyz` 200 | 2027-01-01T11:20:26.495Z | same core process, no restart |
| **Recovery time** | **405 ms** | bound 30 000 ms |

After recovery: `SELECT 1` succeeds on the writes, reads and outbox pools; the pre-restart row is
still there (1 row); the outage write retried with its `Idempotency-Key` gives 201 and exactly one
row; its second retry (422) and the repeated pre-restart write (422) add no row. REST writes on this
base only require the key (no route replays by it), so the party's unique `code` is what refuses
the repeats.

Cleanup: after the run `docker ps -a --filter name=toolaah-cr215-` and
`docker network ls --filter name=toolaah-cr215-` list nothing (end of pg_restart-pass.log).

## 2. `recovery_cr215` e2e (Lakshmana ruling, ADR-052 addendum 2027-01-01)

`cargo test -p toolaah-e2e --lib recovery_cr215 -- --include-ignored --test-threads 1`
(`recovery_cr215::d01_core_recovers_after_postgres_only_restart`, not edited).

The test boots the PC-only stack from the images that `ops/pc-deploy/pin/images.lock` and
`deploy/compose.pc-only.yaml` pin. Both are outside this job's owned paths (`ops/**` and `deploy/**`
are out of scope in the spec), and the committed pin names a `toolaah-core` image built from
9860e5e3, which has no fix. So the test was run twice:

| Run | Images | Result | Log |
|---|---|---|---|
| Throwaway local commit fc2d68e5 on top of 9bc4cdab (never pushed): `bash ops/pc-deploy/build-images.sh` rebuilt the images from 9bc4cdab and rewrote the pin ([e2e-local-pin.diff](e2e-local-pin.diff), [build-images.log](build-images.log)) | `toolaah-core@sha256:585af45a...`, built from this branch | **1 passed** in 196 s | [recovery_cr215-pass.log](recovery_cr215-pass.log) |
| Branch HEAD 9bc4cdab as pushed (committed pin) | `toolaah-core@sha256:9f7227b1...`, built from 9860e5e3 | 1 failed: `timed out after 300s waiting for recovered after Postgres restart`, core `(unhealthy)` | [recovery_cr215-committed-pin-fail.log](recovery_cr215-committed-pin-fail.log) |

So the fix makes the e2e pass once the pin names images built from it. The branch cannot carry
that pin refresh inside its owned paths. A human decides whether this PR may commit the two
regenerated pin files or whether a follow-up rebuilds the pin after merge. The images from the
passing run stay on the PC tagged `toolaah-core:cr215-9bc4cdab`, `toolaah-postgres:cr215-9bc4cdab`
and `toolaah-wa-bridge:cr215-9bc4cdab`. The `:pc-only` tags were put back on the 9860e5e3 images,
so the committed pin and other jobs are unaffected.
