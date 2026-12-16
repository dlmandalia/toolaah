# CR-168 defects (D-648; live run run.log, tests linux.log)

Run: `bash evidence/CR-168/run.sh` (scratch project `toolaah-cr168`, 55432 not published, under
`flock /home/dipen/.toolaah-factory/live-u322.lock`, core :18080 and bridge :18082 fake clocks
advanced together in 20 s steps). Tests: `bash evidence/CR-168/tests.sh linux` on the factory's
scratch test database (each test makes and drops its own schema).

## Rows

| # | What | Where | Follow-up |
|---|------|-------|-----------|
| 1 | Open. `POST /v1/ops/outbox/requeue` has no `contracts/openapi` entry. `contracts/**` is read-only for this CR (spec Assumption 2, approved in feedback-1). | `crates/toolaah-core-bin/src/wire/admin.rs` `REQUEUE`; mounted in `app.rs` `router_with`. `contracts/openapi/core-v1.yaml` has no `/v1/ops/*` path. | A follow-up contract CR adds the path (bearer, `X-Actor`, `{"ids":[...]}`, 200 `{requeued, unchanged}`, 401 / 422 / 503 problems). |
| 2 | Open. The requeue route's admin auth is the bridge bearer (`core_bridge_token`), because core has no admin role or login (FR-1, FR-4). Accepted for this CR by the approver (feedback-1 item 2), but anyone holding the bridge token can requeue. | `wire/admin.rs` `bearer_ok`; `app.rs` passes the api's `bridge_auth` (or the deny-all `NoBridge`). | A follow-up CR adds a dedicated ops token (its own secret file and `BridgeAuth`-style check) and moves the route to it. |
| 3 | Open, doc drift. `04-lld/02-w2-core-bin.md` §2 `scheduler` row still says "30 min reminders". The code now runs the pass at the next trade's due time and at least every 60 s. `04-lld/**` is read-only for this CR. | `04-lld/02-w2-core-bin.md` line 32. | An LLD doc update: "FR-72 reminders at each trade's due time, at least every 60 s (CR-168)". |
| 4 | Open, doc drift. The `workers/outbox.rs` module doc says a row of another kind "is left to its claim lease". Since CR-168 a lapsed lease is a counted failed attempt, so on an unscoped store such a row would burn attempts and end `DEAD` without a real send. No production path builds an unscoped worker store (all three claimers use `PgOutboxStore::for_kinds`), so nothing changes at run time. `workers/outbox.rs` is not owned. | `crates/toolaah-core-bin/src/workers/outbox.rs` lines 14-16 and the `deliver_batch` skip. | Reword the doc in the next CR that owns `workers/outbox.rs`: "a row of another kind is never claimed (kind-scoped store); on an unscoped store it would lapse as a failed attempt". |
| 5 | Accepted (spec Assumption 7). A lease that expires between `expire_leases` and `claim` inside one `claim_batch` is re-claimed once without being counted, because `claim` keeps its CR-070-tested behaviour. It is counted at its next lapse, so at most one uncounted attempt per lapse. | `crates/toolaah-outbox/src/queue/mod.rs` `claim_batch`; `store.rs` `claim` doc. | None unless a stricter bound is wanted; then `claim` would have to skip expired leases, which changes `tests/e2e/cr_070_kind_claim` h14. |
| 6 | Accepted (spec Assumption 8). `outbox_dead_total` is an in-process counter: it starts at 0 on each core start and never goes down (a requeue does not lower it). It is visible only in the ERROR lines; there is no metrics endpoint. | `crates/toolaah-metrics/src/metrics/dead.rs`. | A metrics exporter, if one is added, can read `DEAD_ROWS`. |
| 7 | Note. The CR-166 unit test `post_only_row_stays_claimed_until_acked_and_records_the_sent_id` and `bridge_seams_post_only_row_claimed_until_ack_records_sent_id` now advance past the first backoff after the lease, and compare the re-handed ids sorted: each lapsed row gets its own backoff jitter, so rows come back in due order, not id order. Every other assertion is unchanged. | `crates/toolaah-core-bin/src/bridge.rs` tests; `crates/toolaah-core-bin/tests/bridge_seams.rs`. | None. |

No `tests/e2e/**` test looked wrong. `tests/e2e/cr_070_kind_claim` compiles unchanged and passes on
the scratch stack's Postgres (run.log). The CR-070 module needs a migrated `outbox` table, which the
factory test database (55433) lacks, so on that database every case fails at its sandbox setup
(`relation "outbox" does not exist`, in `Sandbox::new` before any store call); run.sh therefore runs
it on the scratch stack.
