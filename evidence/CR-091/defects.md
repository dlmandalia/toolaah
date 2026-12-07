# CR-091 defects: follow-ups for the merger (2026-12-07)

CR-091 (#684) adds `contracts/sql/0224_number_settlement_grants.sql`: `grant select, insert` and
`grant update (state)` on `do_number` and `note_number`, and `grant select, insert` and
`grant update (id)` on `settlement`, all to `toolaah_app`, and nothing else. That resolves
`evidence/CR-081/defects.md` D3 and D4 and the open item in `evidence/U2.37/defects.md` item 5 and
`evidence/CR-072/defects.md` D4 for these three tables. The before/after privilege diff in `linux.log`
adds exactly those table and column privileges for `toolaah_app` and nothing for any other role or
relation; a second apply leaves every dump identical. As `toolaah_app`, the DO pack / revise, note issue
/ cancel and settle statements run (SQLSTATE `00000`), and DELETE, TRUNCATE and UPDATE of a non-granted
column on each table are still refused with `42501`. Without 0224 the `cr091_` tests fail with
`42501 permission denied for table do_number`, `note_number` and `settlement` (`red.log`).

The items below are not fixed here.

## G1: no full DO-pack, note-issue or settle run as `toolaah_app` (harness gap)

The toolaah-do (`crates/toolaah-do/tests/pg/harness.rs`) and toolaah-notes Postgres harnesses connect
as the owner of the test schema, so a full DO-pack, note-issue or settle path cannot run as
`toolaah_app` without changing them, which the spec rules out. CR-091 covers the statements of those
paths that touch the three tables instead: `raw_sql_invoice::cr091` runs them as `toolaah_app` on a
fresh database, and `run.sh` probes them, with the other relations they read or write, as
`toolaah_app` (`linux.log`, "Requirement 1" and "Probes after 0224"). A follow-up that wants the whole
path proved as `toolaah_app` needs a harness that logs in as that role (as `raw_sql_invoice` does).

## G2: relations still denied to `toolaah_app` (none on these paths)

The "Requirement 1" section of `linux.log` lists every table and view in `public` where `toolaah_app`
has no privilege at all, and every sequence without USAGE. Before 0224 the relations were exactly
`do_number`, `note_number` and `settlement`; after 0224 no table or view is listed. Every identity
sequence (`*_id_seq`, including `do_number_id_seq`, `note_number_id_seq` and `settlement_id_seq`)
has no USAGE for `toolaah_app`. That needs no grant: the columns are `generated always as identity`,
and the INSERTs as `toolaah_app` succeed after 0224 without it. Nothing else these three paths touch
was found denied, so 0224 grants no other relation.

## G3: `toolaah_ro` has no SELECT on `do_number`, `note_number` or `settlement`

Like `toolaah_app` before 0224, `toolaah_ro` was never granted these three tables (0014's blanket
grant ran before 0200 and 0201). Read-only tools and reports that read them as `toolaah_ro` will get
`42501`. Grants to any role other than `toolaah_app` are out of scope for CR-091; a follow-up CR should
decide what `toolaah_ro` needs.

## G4: `settlement` immutability is enforced only by the lack of a writer

`0200_note.sql` says `settlement` is immutable ("no UPDATE writer"), but no trigger enforces it. With
0224, `toolaah_app` holds UPDATE on `settlement.id` only, because PostgreSQL requires UPDATE on at least
one column for `SELECT ... FOR SHARE` (`toolaah_docs::invoice::sql::SETTLEMENT_SHARE`). `id` is
`generated always as identity`, so the only UPDATE the app could run is `SET id = DEFAULT`, which would
fail on any row a `note` references (FK) and renumber an unreferenced one. Every other column UPDATE is
refused (`42501`, `cr091_delete_truncate_other_column_update_denied`). An immutability trigger (DDL
beyond grants) is out of scope here; a follow-up CR may add one if the approver wants that residual risk
closed.

## G5: toolaah-read `delivery_net_g7` fails 3 tests on origin/main (not CR-091)

In AC7 (`linux.log`, `windows.log`), `cargo test -p toolaah-read --features postgres` fails
`credit::g61_12_over_stamp_breaks_identity`, `read::a16_shared_trade_shows_once` and
`read::g61_5_members_pending_zero_and_fulfilled_gone` with value assertions, not `42501`. The same three
fail with 0224 moved out of the tree (`linux.log`, "AC7 note"), so they predate CR-091. They are open as
CR-089 (#681: a16, g61_5) and CR-090 (#682: G-61-12). The other toolaah-read targets and the
toolaah-do, toolaah-docs, toolaah-notes and toolaah-delivery suites pass. `run.sh` runs toolaah-read with
`--skip g61_2_remainder_full`, the 10^6-case test its doc comment excludes from the standard run.
