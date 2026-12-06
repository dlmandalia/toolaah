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

## Note: the trait does not need the kind

The kind set lives on `PgOutboxStore`; `OutboxStore`, `Queue` and `MemStore` are unchanged. No
trait change was needed: each worker owns its own `Queue` over its own scoped store.

## Note: no index on `kind`

The filter is `kind = ANY($n::text[])` in the claim's `picked` select, served by
`outbox_due_ix` (`contracts/sql/0015_ledger_indexes.sql`, `due_at` where `state in ('NEW',
'CLAIMED')`) plus a filter. An index on `kind` (a new migration in `contracts/sql/**`) is out of
scope; revisit only if claim latency shows it.
