//! U3.30 M14+M21 raw-SQL attacks on the invoice guards (04-lld/09-delta-v048-data.md §1-§4;
//! contracts/sql/0206-0208): R1-R13, R21-R25, R28, R30 and `tgenabled = 'O'`. Each test creates
//! its own database `toolaah_u330_*` from the URL in `TOOLAAH_TEST_PG_URL`, applies every
//! `contracts/sql/*.sql` in filename order as that (owner) role, attacks it on a connection logged
//! in as `toolaah_app`, then drops it with `DROP DATABASE … WITH (FORCE)`. A missing variable or
//! server fails every test; see README.md.
//!
//! Every test path carries `raw_sql_invoice`, so `cargo test -p toolaah-docs --features postgres
//! -- raw_sql_invoice` selects them all.

#[cfg(feature = "postgres")]
mod harness;
#[cfg(feature = "postgres")]
mod raw_sql_invoice;

/// Without the `postgres` feature the crate has no PostgreSQL client, so the target compiles only
/// this test, which fails when run instead of passing with nothing checked.
#[cfg(not(feature = "postgres"))]
#[test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
fn raw_sql_invoice_needs_postgres_feature() {
    panic!(
        "raw_sql_invoice needs `--features postgres` (the sqlx client) and TOOLAAH_TEST_PG_URL \
         (see crates/toolaah-docs/tests/raw_sql_invoice/README.md)"
    );
}
