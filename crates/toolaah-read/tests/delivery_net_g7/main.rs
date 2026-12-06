//! U3.32 slice 1, FR-163 G7 database-level tests (04-lld/12-delta-v061-g7.md G-61-2, -4, -5, -7,
//! -10, -12, -13, -14; 12-delta-v061-g7b.md A4, A5, A7, A8, A15, A16, A19, A20; guards §1, §2;
//! data §1). Each test creates its own database `toolaah_u332_*` from the URL in
//! `TOOLAAH_TEST_PG_URL`, applies every `contracts/sql/*.sql` in filename order as that (owner)
//! role, seeds fixtures as the owner, runs every attack and every allowed-direction statement on a
//! connection logged in as `toolaah_app`, then drops it with `DROP DATABASE … WITH (FORCE)`. A
//! missing variable or server fails every test; see README.md.
//!
//! Every test path carries `delivery_net_g7`, so `cargo test -p toolaah-read --features postgres
//! -- delivery_net_g7` selects them all. The end-to-end flows and the benches are follow-ups
//! (evidence/U3.32/coverage.md).

#[cfg(feature = "postgres")]
mod delivery_net_g7;
#[cfg(feature = "postgres")]
mod fixture;
#[cfg(feature = "postgres")]
mod harness;

/// Without the `postgres` feature the crate has no PostgreSQL client, so the target compiles only
/// this test, which fails when run instead of passing with nothing checked.
#[cfg(not(feature = "postgres"))]
#[test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
fn delivery_net_g7_needs_postgres_feature() {
    panic!(
        "delivery_net_g7 needs `--features postgres` (the sqlx client) and TOOLAAH_TEST_PG_URL \
         (see crates/toolaah-read/tests/delivery_net_g7/README.md)"
    );
}
