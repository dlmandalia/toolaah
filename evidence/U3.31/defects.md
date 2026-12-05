# U3.31 defects for the merger

Each item needs a file outside U3.31's `owned_paths`. Nothing here was worked around: the tests assert the rule
as written, and a rule that fails on main is left failing.

## 1. `toolaah_app` cannot read `v_trade_position` or `party_contact` (R4, R6 fail)
Migrations are applied by a superuser or owner, never by `toolaah_app` (`contracts/sql/0014_grants_roles.sql`
header). 0014 grants `toolaah_app` only the relations that existed when it ran. Later files must grant their own.
`0100_read_views.sql` and `0204`/`0208` do this; `0105_v_trade_position.sql` and `0202_party_contact.sql` do not.

- `pending_delivery_g7_r4_readers_exclude_short_closed` fails with `42501 permission denied for view v_trade_position`.
- `pending_delivery_g7_r6_pg_locks_access_share_only` fails at `PgReportTx::party_ids_for_number` (the §5 actor read)
  with `INTERNAL "database error"`; the SQLSTATE under it is `42501 permission denied for table party_contact`.
  The report statement's own `pg_locks` capture passes and is in `pg_locks.txt`.

Reproduced by hand on the same server: every `contracts/sql/*.sql` applied by `postgres` into a fresh database, then
read as `toolaah_app`:

```
$ psql -U toolaah_app -d grantcheck -c "select count(*) from party_contact" -c "select count(*) from v_trade_position"
ERROR:  permission denied for table party_contact
ERROR:  permission denied for view v_trade_position
$ psql -U postgres -d grantcheck -Atc "<public tables and views without SELECT for toolaah_app>"
do_number|r|f
note|r|f
note_number|r|f
party_contact|r|f
party_send_switch|r|f
settlement|r|f
v_trade_position|v|f
```

Needs: a new migration (M00 / the CR batch) with `grant select on v_trade_position to toolaah_app, toolaah_ro` and the
grants `party_contact` and `party_send_switch` need. Owners of the files that missed them: U1.66 (`0105`), U2.39
(`0202`). The other relations in the list are outside this report and are listed for the merger only.

## 2. The e2e half cannot pass on main (AC 7)
`tests/e2e/pending_delivery/` (12 tests) compiles and lists, but was not run against a stack. It would fail, as the spec
requires, because these U2.54 defects are still open (`evidence/U2.54/defects.md`, `evidence/CR-056/notes.md`):

- **(b)** `GET /v1/reports/pending-delivery` is not mounted. `crates/toolaah-core-bin/src/wire/pending_delivery.rs`
  has the router and seam trait, but there is no seam impl, `crates/toolaah-core-bin/Cargo.toml` has no
  `toolaah-read`, and `app.rs` does not merge the router. R7, R8, the HTTP half of the PRD fixture and 3007 get 404.
- **(c)** No `ActorResolver` adapter over `toolaah_party::jid_lookup::resolve_actor`.
- **(d)** `crates/toolaah-core-bin/src/wire/wa.rs` does not call `PendingDelivery::wa` or render through M22 (U2.55).
  R15, R9-R11b, the WA half of the PRD fixture and the WA retry text get no reply.

Owner: the wave integrator / core-bin (`crates/toolaah-core-bin/src/wire/**`, `Cargo.toml`, `app.rs`).

## 3. R9-R11b are in the e2e module, not the G7 target
`toolaah_read::pending_delivery` takes the actor through the `ActorResolver` trait and does not resolve it itself, and
`toolaah-read` cannot depend on `toolaah-party` without editing `crates/toolaah-read/Cargo.toml`. Per spec
Requirement 12, R9, R10, R11 and R11b are `pending_delivery::tests::r9_*`, `r10_*`, `r11_*` and `r11b_*` in the e2e
module, so they are blocked by item 2.

## 4. R14 drives the stamp statement, not the U1.41 settle path
The CR-034 hook `toolaah_delivery::extra_short::stamp_settle_closed_short` and its constant
`SETTLE_CLOSED_SHORT_STAMP_SQL` live in `toolaah-delivery`, which `toolaah-read` does not depend on. R14 restates that
statement verbatim (`tests/pending_delivery_g7/fixture.rs` `STAMP_SQL`) and tests it and
`trg_trade_closed_short_immut` directly as `toolaah_app`. Calling the hook itself would need a `toolaah-delivery`
dev-dependency in `crates/toolaah-read/Cargo.toml` (M26 manifest, owner U2.54 / CR batch). The same-transaction check
is the stamp with its transaction; the FR-127 note in that transaction is U2.57's.

## 5. Windows host has no Rust toolchain
`cargo` is not installed on Windows (`where.exe cargo` finds nothing), so `windows.log` runs the gate command from
PowerShell through WSL2, as the factory glue allows (WSL2 counts as the Windows host; same as `evidence/CR-056`).
