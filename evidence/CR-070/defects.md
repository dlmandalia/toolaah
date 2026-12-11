# CR-070 defects: follow-ups outside the owned paths (2026-12-06)

CR-070 owns `crates/toolaah-outbox/src/pg/**`, `crates/toolaah-outbox/src/queue/**`,
`crates/toolaah-outbox/tests/pg/**` and `evidence/CR-070/**`; the spec narrows the code change to
`src/pg/**`. These follow-ups need files outside those paths.

## D1: 04-lld does not mention the scoped constructor (doc drift)

`04-lld/02-w2-core-bin.md` §2 (worker table, rows `outbox`, `holding`, `reallot`) gives each
worker's kinds but not how its queue is limited to them. `04-lld/12-delta-u2-00-split.md` (row
U2.00j, and the U2.00q wiring paragraph) says only "queue from `PgDb::outbox()`". Both should say
each worker's `Queue` sits on `PgOutboxStore::for_kinds(PgDb::outbox(), <its kinds>)`, not
`PgOutboxStore::new`, which claims every kind. `04-lld/**` is outside this CR.

## D2: core-bin wiring must use the scoped constructor (U2.00q)

`crates/toolaah-core-bin/src/workers/outbox.rs` documents that the queue handed to `spawn_with`
"must claim only `KINDS`" and today skips foreign rows in `deliver_batch`, leaving them to their
lease. When U2.00q wires the `outbox`, `reallot` and `holding` workers, each must build its store
with `PgOutboxStore::for_kinds`: `outbox` with `workers::outbox::KINDS`, `reallot` with
`["reallot"]`, `holding` with `["holding"]`. With an unscoped store the workers still claim each
other's rows. The final kind sets are U2.00q's decision; CR-070 only uses them as test data.

## D3: post-0012 kinds cannot be served by a scoped store

`contracts/sql/0204_booking_post.sql` widens the `outbox.kind` CHECK with `booking_post`, and
`contracts/sql/0207_dest_jid_banner.sql` has indexes on kinds `invoice_sheet_mirror` and
`query_escalate`. `pg/queue.rs` `kind()` still knows only the ten 0012 kinds, so `for_kinds`
refuses these (`VALIDATION` on `kinds`) and an unscoped claim of such a row is `INTERNAL`. Out of
scope per the spec; a separate change must add them to `kind()` (and `OutboxKind`) before any
worker can claim them.

## D4: workspace `cargo test` fails in `raw_sql_constraints` on this branch (gate blocker)

The holdout commit on this branch (c2ce012) adds `toolaah-outbox = { features = ["postgres"] }` to
`tests/e2e/Cargo.toml`. Cargo unifies features, so `cargo test --workspace` (factory/checks.sh) now
builds `toolaah-outbox` with `postgres`, which compiles
`crates/toolaah-outbox/tests/raw_sql_constraints` (`#![cfg(feature = "postgres")]`, U3.28). Those 27
tests fail by design when `TOOLAAH_TEST_PG_URL` is unset (its README: "Nothing skips"), so the gate
exits 101. The CR-070 code is not involved: every other workspace test and workspace clippy pass.
A fix needs a protected path (`tests/e2e/Cargo.toml`) or a file outside CR-070's owned paths
(`crates/toolaah-outbox/Cargo.toml` `required-features`/a test-level gate, or
`raw_sql_constraints/main.rs`), or the gate must export `TOOLAAH_TEST_PG_URL`. Human decision.

Round 2 (2026-12-06, decision: keep the feature; the gate exports `TOOLAAH_TEST_PG_URL`). The gate
now exports the URL, which points at the shared compose test server (`compose.test.yml`, host port
55432). That server had exited (Docker exit 255 at 12:30 UTC), and restarting the container fixed
the first error, "Connection refused". The superuser now connects and
`owner::tgenabled_guards_origin_mode` passes. The other 26 tests still fail when the harness logs in
as `toolaah_app` with no password: `password authentication failed for user "toolaah_app"`. The
server's `pg_hba.conf` trusts only `127.0.0.1/32` and `::1/128` inside the container. Host
connections through the Docker port mapping arrive from the bridge network, so they match
`host all all all scram-sha-256`. The README requires trust login for `toolaah_app` and
`toolaah_ops`. This is a gate-environment gap, not a SQL or product error. The fix is to point the
URL at a trust-auth PG16 cluster (see the README `initdb --auth=trust` recipe) or to give the test
server a trust rule for the host. The tests never alter `pg_hba.conf`, and neither did the builder.

Resolved by CR-078 (#653, on main as PR #661; ruling-0108, feedback-4). `crates/toolaah-outbox`
now gates `raw_sql_constraints`, `raw_sql_query_escalate` and `pg` with
`required-features = ["pg-tests"]`, so the holdout's `features = ["postgres"]` line in
`tests/e2e/Cargo.toml` (kept, not reverted) no longer builds any PostgreSQL test target in a
default `cargo test --workspace`. This branch is rebased onto that main; CR-070's `tests/pg/kinds.rs`
is part of the `pg` target and runs only with `--features pg-tests` (evidence in `linux.log` and
`windows.log`). `red.log` predates CR-078 and so names `--features postgres`.

## Note: the trait does not need the kind

The kind set lives on `PgOutboxStore`; `OutboxStore`, `Queue` and `MemStore` are unchanged. No
trait change was needed: each worker owns its own `Queue` over its own scoped store.

## Note: no index on `kind`

The filter is `kind = ANY($n::text[])` in the claim's `picked` select, served by
`outbox_due_ix` (`contracts/sql/0015_ledger_indexes.sql`, `due_at` where `state in ('NEW',
'CLAIMED')`) plus a filter. An index on `kind` (a new migration in `contracts/sql/**`) is out of
scope; revisit only if claim latency shows it.
