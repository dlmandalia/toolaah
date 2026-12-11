//! U3.31 G7 correctness tests for the FR-157 pending-delivery report: rules R1-R6 and R12-R14 of
//! 04-lld/10-delta-v053-data.md §7 against PostgreSQL 16, through `toolaah_read::pending_delivery`
//! and the CR-056 `toolaah_read::pg` adapter. R7, R8, R9-R11b and R15 are in
//! `tests/e2e/pending_delivery/`: the actor resolver adapter is not in this crate.
//!
//! Every database test is `#[ignore]`d with a reason, because the workspace run has no database.
//! Run them with the `postgres` feature, an admin URL in `TOOLAAH_TEST_PG_URL` and
//! `--include-ignored` (evidence/U3.31/README.md). Without the feature, or without the variable,
//! each one fails and says why; none passes without running. Every test name carries
//! `pending_delivery_g7` and its rule id. The database tests run one at a time.
//!
//! R4's reader test and R6 read `v_trade_position` and `party_contact` as `toolaah_app`; CR-072's
//! `0219_toolaah_app_grants.sql` grants that, and the CR-072 test pins its content without a database.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the seam signatures
// trip result_large_err, as in tests/pg/main.rs.
#![allow(clippy::result_large_err)]

#[cfg(feature = "postgres")]
mod explain;
#[cfg(feature = "postgres")]
mod fixture;
mod grants;
#[cfg(feature = "postgres")]
mod harness;
#[cfg(feature = "postgres")]
mod locks;
#[cfg(feature = "postgres")]
mod readers;
#[cfg(feature = "postgres")]
mod report;
mod scan;
#[cfg(feature = "postgres")]
mod stamp;
#[cfg(feature = "postgres")]
mod support;
#[cfg(feature = "postgres")]
mod timeout;

/// One database test: ignored with the U3.28/U3.30 reason (or the owner CR's reason, when one is
/// given), and a failure when built without the `postgres` feature.
macro_rules! db_test {
    ($name:ident => $body:path) => {
        db_test!($name => $body, "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored");
    };
    ($name:ident => $body:path, $reason:literal) => {
        #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
        #[ignore = $reason]
        async fn $name() {
            #[cfg(feature = "postgres")]
            {
                // One database test at a time: R12 times 2 s budgets, and parallel databases and
                // migrations on one server would eat into them.
                let _serial = harness::SERIAL.lock().await;
                $body().await;
            }
            #[cfg(not(feature = "postgres"))]
            panic!(
                "{} needs the postgres feature: cargo test -p toolaah-read --features postgres -- pending_delivery_g7 --include-ignored",
                stringify!($name)
            );
        }
    };
}

db_test!(pending_delivery_g7_r1_short_closed_absent => report::r1_short_closed_absent);
db_test!(pending_delivery_g7_r2_grand_equals_section_sums => report::r2_grand_equals_section_sums);
db_test!(pending_delivery_g7_r2_predicate_and_fr17_identities => report::r2_predicate_and_fr17_identities);
db_test!(pending_delivery_g7_r2_rr_snapshot_under_concurrent_deliveries => report::r2_rr_snapshot_under_concurrent_deliveries);
db_test!(pending_delivery_g7_r3_no_date_row_not_merged => report::r3_no_date_row_not_merged);
db_test!(pending_delivery_g7_r4_short_closed_view_row => readers::r4_short_closed_view_row);
db_test!(pending_delivery_g7_r4_readers_exclude_short_closed => readers::r4_readers_exclude_short_closed);
db_test!(pending_delivery_g7_r4_non_short_rows_unchanged => readers::r4_non_short_rows_unchanged);
db_test!(pending_delivery_g7_r6_pg_locks_access_share_only => locks::r6_pg_locks_access_share_only);
db_test!(pending_delivery_g7_r12a_statement_timeout_3007 => timeout::r12a_statement_timeout_3007);
db_test!(pending_delivery_g7_r12b_acquire_miss_3007 => timeout::r12b_acquire_miss_3007);
db_test!(pending_delivery_g7_r13_explain_both_plans => explain::r13_explain_both_plans);
db_test!(pending_delivery_g7_r14_stamp_same_txn_rollback => stamp::r14_stamp_same_txn_rollback);
db_test!(pending_delivery_g7_r14_second_stamp_is_noop => stamp::r14_second_stamp_is_noop);
db_test!(pending_delivery_g7_r14_trigger_rejects_rewrite_and_clear => stamp::r14_trigger_rejects_rewrite_and_clear);

#[test]
fn pending_delivery_g7_r5_no_row_lock_clause() {
    scan::r5_no_row_lock_clause();
}

#[test]
fn pending_delivery_g7_cr072_grants_select_only() {
    grants::cr072_grants_select_only();
}
