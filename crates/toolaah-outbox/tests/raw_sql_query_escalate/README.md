# raw_sql_query_escalate (U3.30, M14+M21)

Raw-SQL attacks on the `query_escalate` outbox guards (`04-lld/09-delta-v048-data.md` §1-§4;
`contracts/sql/0207_dest_jid_banner.sql`, `0208_invoice_query_guards.sql`, and
`gowa_presend_class` from `0204_booking_post.sql`): R17-R20, R26 and R27. Every attack runs on a
connection logged in as `toolaah_app` (asserted: `current_user = session_user = 'toolaah_app'`,
not a superuser).

Server, variable and teardown are as in `crates/toolaah-docs/tests/raw_sql_invoice/README.md`:
PostgreSQL 16, `TOOLAAH_TEST_PG_URL` (a role that may CREATE and DROP DATABASE), `toolaah_app` by
trust auth, one `toolaah_u330_*` database per test, dropped `WITH (FORCE)` even on panic. When
`TOOLAAH_TEST_PG_URL` is unset or empty the tests read `TOOLAAH_TEST_DB_URL` instead (an alias, so
CI can export both from one value).

## Run

Linux (bash):

```
export TOOLAAH_TEST_PG_URL=postgres://postgres@127.0.0.1:7410/postgres
cargo test -p toolaah-outbox --features pg-tests --test raw_sql_query_escalate -- --include-ignored
```

Windows (pwsh):

```
$env:TOOLAAH_TEST_PG_URL = "postgres://postgres@127.0.0.1:7410/postgres"
cargo test -p toolaah-outbox --features pg-tests --test raw_sql_query_escalate -- --include-ignored
```

The database code compiles only with `--features pg-tests`; without it the target holds one
ignored test that fails when run. Every test path carries `raw_sql_query_escalate`.

| Test | Attack | Expected |
|---|---|---|
| r17_back_to_new | CLAIMED -> NEW, UNKNOWN -> NEW | `P0001 toolaah:outbox_qe` |
| r17_to_dead | CLAIMED -> DEAD | `P0001 toolaah:outbox_qe` (seen; DEAD CHECK accepted) |
| r18 | 2nd live row for the same `ask_id` | `23505 uq_outbox_qe_live` |
| r19 | NEW -> CLAIMED with null `allowlist_version`; with null `claim_until` | `23514 outbox_qe_claimed_check` |
| r20 | DELETE a live (CLAIMED) row | `42501` |
| r26 | escalate INSERT with no banner | INSERT ok; COMMIT `P0001 toolaah:qe_banner` |
| r27 | INSERT, UPDATE, DELETE `gowa_presend_class` | `42501` each |
