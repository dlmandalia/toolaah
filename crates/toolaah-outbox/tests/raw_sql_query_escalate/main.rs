//! U3.30 M14+M21 raw-SQL attacks on the query_escalate outbox guards (04-lld/09-delta-v048-data.md
//! §1-§4; contracts/sql/0207, 0208, and `gowa_presend_class` from 0204): R17-R20, R26 and R27.
//! Each test creates its own database `toolaah_u330_*` from the URL in `TOOLAAH_TEST_PG_URL`,
//! applies every `contracts/sql/*.sql` in filename order as that (owner) role, attacks it on a
//! connection logged in as `toolaah_app`, then drops it with `DROP DATABASE … WITH (FORCE)`. A
//! missing variable or server fails every test; see README.md.
//!
//! Every test path carries `raw_sql_query_escalate`, so `cargo test -p toolaah-outbox --features
//! postgres -- raw_sql_query_escalate` selects them all.

#[cfg(feature = "postgres")]
mod harness;
#[cfg(feature = "postgres")]
mod raw_sql_query_escalate;

/// Without the `postgres` feature the crate has no PostgreSQL client, so the target compiles only
/// this test, which fails when run instead of passing with nothing checked.
#[cfg(not(feature = "postgres"))]
#[test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
fn raw_sql_query_escalate_needs_postgres_feature() {
    panic!(
        "raw_sql_query_escalate needs `--features postgres` (the sqlx client) and \
         TOOLAAH_TEST_PG_URL (see crates/toolaah-outbox/tests/raw_sql_query_escalate/README.md)"
    );
}
