# raw_sql_constraints (U3.28, M09+M21)

Raw-SQL attacks R1-R25 on the booking_post guards (`04-lld/08-delta-v042-data.md` §2-4;
`contracts/sql/0204_booking_post.sql`, `0205_booking_post_guards.sql`), plus the
`pg_trigger.tgenabled = 'O'` check for the nine guard triggers. Every attack runs on a connection
logged in as `toolaah_app` (R18 also as `toolaah_ops`), never through `SET ROLE`. Each rejection is
asserted by SQLSTATE plus the trigger rule token (`toolaah:<rule>`) or the constraint name.

## Server

- PostgreSQL **16**, reachable from the test host.
- `TOOLAAH_TEST_PG_URL`: a `postgres://` URL for a **superuser** (the migration role), pointing at an
  admin database such as `postgres`. When it is unset or empty the tests read `TOOLAAH_TEST_DB_URL`
  instead (an alias, so CI can export both from one value). They read nothing else.
- `toolaah_app` and `toolaah_ops` must be able to log in from the test host **without a password**
  (trust auth), as in the throwaway clusters of `evidence/U0.13`. The roles themselves come from
  `contracts/sql/0014_grants_roles.sql` (`IF NOT EXISTS`); the tests never alter roles, passwords or
  `pg_hba.conf`.
- If both variables are unset or empty, the URL is invalid, or the server cannot be reached, every
  test fails with a message naming `TOOLAAH_TEST_PG_URL`. Nothing skips. The password is never printed.

For the < 30 s budget on a loaded host, start the throwaway cluster with `-c fsync=off` (each test
runs `CREATE DATABASE`), for example:

```
initdb -D /tmp/pg16 -U postgres --auth=trust
pg_ctl -D /tmp/pg16 -o "-p 7310 -c listen_addresses=127.0.0.1 -c fsync=off" start
```

## Run

Linux (bash):

```
export TOOLAAH_TEST_PG_URL=postgres://postgres@127.0.0.1:7310/postgres
cargo test -p toolaah-outbox --features pg-tests -- raw_sql_constraints
```

Windows (pwsh):

```
$env:TOOLAAH_TEST_PG_URL = "postgres://postgres@127.0.0.1:7311/postgres"
cargo test -p toolaah-outbox --features pg-tests -- raw_sql_constraints
```

List the tests: `cargo test -p toolaah-outbox --features pg-tests --test raw_sql_constraints -- --list`.

The target needs the test-only feature `pg-tests` (`required-features` in `Cargo.toml`;
`#![cfg(feature = "pg-tests")]`). Without it the target is not built, even when another crate turns
on `toolaah-outbox/postgres`, so `cargo test --workspace` (CI `rust` job, `factory/checks.sh`) needs
no database. With it, a missing or unreachable URL fails every test. The CI job `rust-pg`
(`.github/workflows/ci.yml`, Ubuntu with a `postgres:16` service) runs this target with
`--features pg-tests`.

## What each test does

1. Creates its own database `toolaah_rsc_<pid>_<rule>_<n>` on the superuser connection.
2. Applies every `contracts/sql/*.sql` in filename order as the superuser. A file that creates or
   alters roles (`0014`, `0110`) is applied under `pg_advisory_lock` on the URL's admin database, so
   parallel tests and concurrent runs from other jobs never race on those cluster-wide roles.
3. Seeds fixtures as the superuser (triggers still fire), then attacks as `toolaah_app`.
4. Drops the database with `DROP DATABASE … WITH (FORCE)` whether the test passed or failed. No
   test deletes rows to clean up; the only DELETEs are attacks that must fail (R18, R21, R22).

A run killed from outside (SIGKILL) cannot drop its databases; remove leftovers with
`select datname from pg_database where datname like 'toolaah_rsc_%'` and `DROP DATABASE`.

| Test | Attack | Expected |
|---|---|---|
| r01 | outbox INSERT with `attempt_no <> attempt_seq` | `P0001 toolaah:bp_attempt` |
| r02 | outbox INSERT while the parent is HELD_UNPOSTED | `P0001 toolaah:bp_attempt` |
| r03 | outbox UNKNOWN -> NEW | `P0001 toolaah:bp_no_requeue` |
| r04 | outbox CLAIMED -> DEAD | `P0001 toolaah:bp_no_requeue` |
| r05 | allowed retry bumps `attempt_seq`, then a 2nd live row of the `idem_key` | `23505 uq_outbox_live_idem` |
| r06 | trade whose parent is SENDING | `P0001 toolaah:bp_posted` |
| r07 | trade with a different `trade_day` | `P0001 toolaah:bp_posted` |
| r08 | 2nd trade with the same `booking_post_id` | `23505 trade_booking_post_id_key` |
| r09 | `auto_attempts = 4` | `23514 booking_post_auto_attempts_check` |
| r10 | POSTED -> SENDING | `P0001 toolaah:bp_edge` |
| r11 | `version` not + 1 (unchanged, + 2) | `P0001 toolaah:bp_edge` |
| r12 | `auto_attempts` reset without `manual_resends + 1` | `P0001 toolaah:bp_edge` |
| r13 | new booking_post with a `dup_key` already in a live trade | `23505 toolaah:bp_dup_trade` |
| r14 | UPDATE `lks_jid_allowlist` dropping the Bullion JID while live | `P0001 toolaah:bullion_pin` |
| r15 | clerk ack without `acked_by` / `seen_in_group` | `23514 booking_post_check1` |
| r16 | `dest_class = 'wa_jid'` | `23514 booking_post_dest_class_check` |
| r17 | re-confirm same `dup_key`/`dup_seq` after DROPPED | allowed |
| r18 | DELETE a CLAIMED booking outbox row | app `42501`; ops `P0001 toolaah:bp_no_del` |
| r19 | kind generic -> booking_post; change `booking_post_id`, `attempt_no`, `idem_key` | `P0001 toolaah:bp_no_requeue` |
| r20 | UPDATE `trade.booking_post_id` | `P0001 toolaah:bp_posted` |
| r21 | INSERT allowlist without the Bullion JID while live; DELETE | `P0001 toolaah:bullion_pin`; `42501` |
| r22 | INSERT, UPDATE, DELETE `gowa_presend_class` | `42501` |
| r23_1 | parent POSTED, then outbox UNKNOWN -> DONE, one txn | COMMIT succeeds |
| r23_2 | outbox UNKNOWN -> DONE, parent still SENDING | UPDATE succeeds; COMMIT `P0001 toolaah:bp_unknown_done` |
| r24 | TRUNCATE booking_post, outbox | `42501` |
| r25 | ALTER TABLE booking_post / outbox DISABLE TRIGGER ALL | `42501 must be owner` |
| tgenabled | the nine 0205 triggers | present, `tgenabled = 'O'` |
