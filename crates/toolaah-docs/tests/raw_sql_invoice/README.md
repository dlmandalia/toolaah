# raw_sql_invoice (U3.30, M14+M21)

Raw-SQL attacks on the invoice guards (`04-lld/09-delta-v048-data.md` §1-§4;
`contracts/sql/0206_invoice.sql`, `0207_dest_jid_banner.sql`, `0208_invoice_query_guards.sql`,
`0221_invoice_do_link.sql`, `0224_number_settlement_grants.sql`): R1-R13, R21-R25, R28, R30, the
CR-082 cases, the CR-091 grant cases, the CR-104 DO revision and pair-lock cases and the `pg_trigger.tgenabled = 'O'` check for the eleven 0208 guard triggers. Every attack runs on a connection logged in as `toolaah_app` (asserted:
`current_user = session_user = 'toolaah_app'`, not a superuser). Each rejection is asserted by
SQLSTATE plus the trigger rule token (`toolaah:<rule>`) or the constraint name.

## Server

- PostgreSQL **16**, reachable from the test host.
- `TOOLAAH_TEST_PG_URL`: a `postgres://` URL for a role that may CREATE and DROP DATABASE and
  applies the migrations (a superuser on a throwaway cluster), pointing at an admin database such
  as `postgres`. The tests read nothing else.
- `toolaah_app` must be able to log in from the test host **without a password** (trust auth). The
  role comes from `contracts/sql/0014_grants_roles.sql`; the tests never alter roles, passwords or
  `pg_hba.conf`.
- If the variable is unset or empty, or the server cannot be reached, every test fails with a
  message naming `TOOLAAH_TEST_PG_URL`. Nothing skips.

A throwaway cluster, for example:

```
docker run -d --rm --name pg16 -p 127.0.0.1:7410:5432 -e POSTGRES_HOST_AUTH_METHOD=trust \
  postgres:16 -c fsync=off
```

## Run

The tests are `#[ignore]`d (reason: needs PostgreSQL), so `cargo test --workspace` lists them as
ignored. The crate's PostgreSQL client (sqlx) is behind its `postgres` feature.

Linux (bash):

```
export TOOLAAH_TEST_PG_URL=postgres://postgres@127.0.0.1:7410/postgres
cargo test -p toolaah-docs --features postgres --test raw_sql_invoice -- --include-ignored
```

Windows (pwsh):

```
$env:TOOLAAH_TEST_PG_URL = "postgres://postgres@127.0.0.1:7410/postgres"
cargo test -p toolaah-docs --features postgres --test raw_sql_invoice -- --include-ignored
```

Every test path carries `raw_sql_invoice`, so `-- raw_sql_invoice` selects them all. Without the
feature the target compiles one ignored test that fails when run, naming the feature and the
variable.

## What each test does

1. Creates its own database `toolaah_u330_<pid>_<rule>_<n>` on the URL's connection.
2. Applies every `contracts/sql/*.sql` in filename order on that (owner) connection. A file that
   creates or alters roles (`0014`, `0110`) is applied under `pg_advisory_lock` on the admin
   database, so parallel tests and other runs never race on those cluster-wide roles. The CR-082
   precheck test applies only the files that sort before `0221`, seeds, then applies 0221 itself;
   the CR-091 red/green test applies the files before `0224`, then applies 0224 twice.
3. Seeds fixtures on the owner connection (triggers still fire), then attacks as `toolaah_app`.
4. Drops the database with `DROP DATABASE … WITH (FORCE)` whether the test passed or panicked. No
   test deletes or truncates rows to clean up; the only DELETE/TRUNCATE statements are attacks.

| Test | Attack | Expected |
|---|---|---|
| r01 | INSERT CURRENT with neither booking nor DO | `23514 invoice_current_keys_check` |
| r02 | INSERT CURRENT with null `party_id` | `23514 invoice_current_keys_check` |
| r03 / r04 | first-CURRENT of a 2nd invoice on party+booking / the same DO (same party) | `23505 uq_inv_live_booking` / `uq_inv_live_do` |
| r05 | 2nd CURRENT naming the same `chain_root_id` | `23505 uq_inv_chain` |
| r06 | `is_current` vs status drift (both ways) | `23514 invoice_is_current_check` |
| r07 | `(issuer, no, fy)` clash | `23505 invoice_issuer_id_invoice_no_fy_key` |
| r08 clash | 2nd row with a taken `supersedes_id` | `23505 uq_inv_supersedes` |
| r08 cycle | two-row `supersedes_id` cycle | UPDATE ok; COMMIT `P0001 toolaah:inv_no_cycle` |
| r09 | 2nd adjust of the same pair | `23505 invoice_adjust_old_invoice_id_new_invoice_id_key` |
| r10 | UPDATE / DELETE invoice_adjust | `42501` (no grant; T4 accepted) |
| r11 | DN ADJUSTED without a ref; with a ref no adjust names | `P0001 toolaah:note_adjusted`; COMMIT `P0001 toolaah:note_adj_ref` |
| r12 | rewrite a DN pointer after a 2nd supersede | `P0001 toolaah:note_adjusted` |
| r13 | DELETE a CURRENT invoice | `42501` |
| r21 | TRUNCATE invoice, outbox, dest_jid, banner, note | `42501` each |
| r22 | `ALTER TABLE invoice DISABLE TRIGGER …` | `42501 must be owner` |
| r23 | INSERT into `gowa_presend_class` | `42501` |
| r24 | party+booking 5 and party+DO 5 both CURRENT | commits |
| r25 | first-CURRENT, `chain_root_id = id`, no `supersedes_id` | commits |
| r28 | `supersedes_id = id` | `23514 invoice_supersedes_self_check` |
| r30 | 2nd `invoice_sheet_mirror` row with the same `idem_key` | `23505 uq_outbox_inv_sheet` |
| tgenabled | the eleven 0208 triggers | present, `tgenabled = 'O'` |
| cr082 bar grants | `invoice_bar` INSERT (the `INVOICE_BAR_INSERT` constant) on a RECEIVED invoice and SELECT; no `bars` / empty `bars`; UPDATE, DELETE, TRUNCATE | 2 rows, sum read; 0 rows; `42501` each |
| cr082 bar bad | `INVOICE_BAR_INSERT` with a missing `bar_no`, a non-integer weight, a missing weight | `23502` / `22P02` / `23502`, 0 rows kept |
| cr082 bar issued | `invoice_bar` INSERT for an issued invoice | `P0001 toolaah:invoice_issued` |
| cr082 bar cap | 129-row INSERT; 128-row INSERT | `P0001 toolaah:invoice_bar_cap`, 0 rows kept; commits, 128 rows |
| cr082 bar dup | two rows with the same `bar_no` for one invoice | `23505 invoice_bar_pkey` |
| cr082 live do | first-CURRENT of a 2nd invoice on the same `do_id`, another party | `23505 uq_inv_live_do` |
| cr082 do once (issued) | issued CURRENT: `do_id` NULL -> 77, 77 -> 77, 77 -> 78, 77 -> NULL, `payload` change | commits, commits, `P0001`, `P0001`, `P0001 toolaah:invoice_issued` |
| cr082 do once (T1) | RECEIVED row: `do_id` 77 -> 78 | `P0001 toolaah:inv_transition` |
| cr082 precheck | files before 0221, two CURRENT on one `do_id` (two parties), then apply 0221 | `P0001` naming `uq_inv_live_do`; index stays `(party_id, do_id)`, no `invoice_bar` |
| cr091 do_number | `do_number` INSERT (toolaah-do `DO_NUMBER_INSERT_SQL`), `state` read, the `current_do` LEFT JOIN, the revise burn, the `rev + 1` INSERT | 1 row, `ISSUED`, ok, 1 row, 1 row |
| cr091 note_number | `NUMBER_INSERT` twice (`ON CONFLICT DO NOTHING`), `MAX_REV`, `NOTE_LOCKED_READ`, `BURN` | 1 row then 0, rev 0, the joined `n`, 1 row |
| cr091 settlement | `SETTLEMENT_INSERT` twice (`ON CONFLICT ... DO NOTHING RETURNING id`), read by id and by `ask_id`, `SETTLEMENT_SHARE` in a txn | id then none, the row, the row, the id |
| cr091 denied | DELETE and TRUNCATE on `do_number`, `note_number`, `settlement`; UPDATE of `n` / `doc_version_id`, `n` / `note_id`, `amount_rupee` / `trade_id` | `42501` each |
| cr091 red/green | files before 0224: `do_number` INSERT, `note_number` INSERT, `SETTLEMENT_SHARE`; then apply 0224 twice | `42501` each; then 1 row, 1 row, the id |
| cr104 rev0 | `DO_CURRENT_REV` for a DO with its rev-0 ISSUED number | `0` |
| cr104 rev1 | the `reissue_do` statements (old version SUPERSEDED, new ISSUED version, burn rev 0, rev 1 on the new version, `doc.current_ver` moved), then `DO_CURRENT_REV` | `1` |
| cr104 no row | `DO_CURRENT_REV` for a DO with no number, a DO whose number is BURNED, a PROFORMA doc with a number, an unknown id | no row each |
| cr104 lock pair | `INVOICE_LOCK_PAIR` in a txn | 2 rows, last column `do_id` (77 / NULL) |

R11 and R12 fail on the merged migrations: `toolaah_app` has no privilege on `note`, so the UPDATE
is `42501` before T5/T5b can run. See `evidence/U3.30/defects.md`.
