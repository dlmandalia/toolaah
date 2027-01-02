//! CR-215 (issue #1010): core recovers by itself after a Postgres-only restart.
//! Moved from CR-214 d02 (ADR-052, 2027-01-01). CR-215 and the final e2e proof
//! must pass this test.
//! Run: cargo test -p toolaah-e2e --lib recovery_cr215 -- --include-ignored --test-threads 1

#[cfg(all(test, unix))]
#[test]
#[ignore = "needs Docker and the pinned images; boots a full isolated stack (~10 min)"]
fn d01_core_recovers_after_postgres_only_restart() {
    crate::cr_214_pc_boot::tests_docker::run_fresh_stack(true);
}
