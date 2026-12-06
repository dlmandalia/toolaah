#![cfg(feature = "pg-tests")]
//! U3.30 M14+M21 raw-SQL attacks on the query_escalate outbox guards (04-lld/09-delta-v048-data.md
//! §1-§4; contracts/sql/0207, 0208, and `gowa_presend_class` from 0204): R17-R20, R26 and R27.
//! Each test creates its own database `toolaah_u330_*` from the URL in `TOOLAAH_TEST_PG_URL` (else
//! `TOOLAAH_TEST_DB_URL`), applies every `contracts/sql/*.sql` in filename order as that (owner)
//! role, attacks it on a connection logged in as `toolaah_app`, then drops it with
//! `DROP DATABASE … WITH (FORCE)`. The target builds only with `--features pg-tests`; then a
//! missing variable or server fails every test (no skip). See README.md.
//!
//! Every test path carries `raw_sql_query_escalate`, so `cargo test -p toolaah-outbox --features
//! pg-tests --test raw_sql_query_escalate -- --include-ignored` runs them all.

mod harness;
mod raw_sql_query_escalate;
