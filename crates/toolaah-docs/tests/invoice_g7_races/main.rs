//! CR-198 G7 F-2 on PostgreSQL 16 (04-lld/09-delta-v048-data.md §3 R14; 09-delta-v048-table.md §4
//! rows 2, 3, 6, 7; 09-delta-v048-budgets.md §1): R14 (`dest_jid`, one JID one class), the
//! first-CURRENT and confirm x100 races, the `pg_locks` lock-order check and the invoice benches.
//! Each test creates its own database `toolaah_cr198_*` from the URL in `TOOLAAH_TEST_PG_URL`,
//! applies every `contracts/sql/*.sql` in filename order as that (owner) role, seeds on the owner
//! and runs every attack, race txn and measured txn on connections logged in as `toolaah_app`, then
//! drops it with `DROP DATABASE … WITH (FORCE)`. A missing variable or server fails every test; see
//! README.md.
//!
//! Every R14, race and lock-order test path carries `invoice_g7_races`, so `-- invoice_g7_races`
//! selects exactly those; the bench path carries `invoice_g7_bench`.

#[cfg(feature = "postgres")]
mod flow;
#[cfg(feature = "postgres")]
mod harness;
#[cfg(feature = "postgres")]
#[path = "bench.rs"]
mod invoice_g7_bench;
#[cfg(feature = "postgres")]
mod invoice_g7_races;

/// Without the `postgres` feature the crate has no PostgreSQL client, so the target compiles only
/// this test, which fails when run instead of passing with nothing checked.
#[cfg(not(feature = "postgres"))]
#[test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
fn invoice_g7_needs_postgres_feature() {
    panic!(
        "invoice_g7_races needs `--features postgres` (the sqlx client) and TOOLAAH_TEST_PG_URL \
         (see crates/toolaah-docs/tests/invoice_g7_races/README.md)"
    );
}
