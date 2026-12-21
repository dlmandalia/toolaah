# cr201_grants (#954, CR-201 defect (a))

`toolaah_app` write grants on `party_contact` and `party_send_switch`
(`contracts/sql/0230_party_contact_dml_grants.sql`; `evidence/CR-201/defects.md` row (a)).

- `pin` reads 0230 and needs no database: the file is exactly the three grants (INSERT and DELETE
  on `party_contact`, UPDATE (`nickname`) on `party_contact`, INSERT and UPDATE on
  `party_send_switch`), all to `toolaah_app`. It runs in plain `cargo test --workspace`.
- `db` runs the real `PgContactStore` and `PgSendSwitchStore` on a `toolaah_app` pool, and every
  other statement on a connection logged in as `toolaah_app` (asserted:
  `current_user = session_user = 'toolaah_app'`, not a superuser). Each refusal is asserted by
  SQLSTATE `42501`.

## Server

- PostgreSQL **16**, reachable from the test host.
- `TOOLAAH_TEST_PG_URL`: a `postgres://` URL for a role that may CREATE and DROP DATABASE and
  applies the migrations (a superuser on a throwaway cluster), pointing at an admin database such
  as `postgres`. The tests read nothing else.
- `toolaah_app` must be able to log in from the test host **without a password** (trust auth). The
  role comes from `contracts/sql/0014_grants_roles.sql`; the tests never alter roles, passwords or
  `pg_hba.conf`.
- If the variable is unset or empty, or the server cannot be reached, every database test fails
  with a message naming `TOOLAAH_TEST_PG_URL`. Nothing skips.

A throwaway cluster, for example:

```
docker run -d --rm --name pg16 -p 127.0.0.1:7410:5432 -e POSTGRES_HOST_AUTH_METHOD=trust \
  postgres:16 -c fsync=off
```

## Run

The database tests are `#[ignore]`d (reason: needs PostgreSQL), so `cargo test --workspace` lists
them as ignored. The crate's PostgreSQL client (sqlx) is behind its `postgres` feature.

Linux (bash):

```
export TOOLAAH_TEST_PG_URL=postgres://postgres@127.0.0.1:7410/postgres
cargo test -p toolaah-party --features postgres --test cr201_grants -- --include-ignored
```

Windows (pwsh):

```
$env:TOOLAAH_TEST_PG_URL = "postgres://postgres@127.0.0.1:7410/postgres"
cargo test -p toolaah-party --features postgres --test cr201_grants -- --include-ignored
```

Every test path carries `cr201_grants`, so `-- cr201_grants` selects them all. Without the feature
the target compiles the pin test and one ignored test that fails when run, naming the feature and
the variable.

## What each database test does

1. Creates its own database `toolaah_cr201_<pid>_<rule>_<n>` on the URL's connection.
2. Applies every `contracts/sql/*.sql` in filename order on that (owner) connection. A file that
   creates or alters roles (`0014`, `0110`) is applied under `pg_advisory_lock` on the admin
   database (the same key as the toolaah-outbox and toolaah-docs raw-SQL targets), so parallel
   tests and other runs never race on those cluster-wide roles.
3. Seeds a `legal_entity`, a `party`, its contact and its switch row on the owner connection, then
   runs the writes as `toolaah_app`.
4. Drops the database with `DROP DATABASE … WITH (FORCE)` whether the test passed or panicked.

| Test | Statements as `toolaah_app` | Expected |
|---|---|---|
| contact insert update delete | `insert_contact` twice on one `(party, number)`, `update_nickname`, `delete_contact` | `Inserted` then `Duplicate`; the nickname changes; the row is gone, the seeded contact stays |
| switch insert update share | `insert_switch`, `update_switch` at the current version, then at a stale one; `SHARE_SWITCH` (`crates/toolaah-outbox/src/pg/handoff.rs:36`) in a txn | `Applied`, `Applied`, `Stale` (row unchanged); the seeded row locked, `0` |
| other writes denied | UPDATE `party_contact` SET `number` / `party_id` / `source_msg_id` / `at`; DELETE FROM `party_send_switch`; TRUNCATE `party_contact`, `party_send_switch` | `42501` each, nothing changed |

With 0230 moved out of `contracts/sql/`, the contact and switch tests fail: `insert_contact` is
refused with `42501 permission denied for table party_contact`.
