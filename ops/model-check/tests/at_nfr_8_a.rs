//! AT-NFR-8-a: replication, parameterised by `sync_mode` (04-lld/02-w2-ops.md §4).

use toolaah_model_check::check;
use toolaah_model_check::replication::{
    ACKED_TXN_LOST, NEVER_DEGRADE, RPO_ZERO, ReplicationModel, SyncMode,
};

fn assert_holds(mode: SyncMode) {
    let out = check(ReplicationModel::new(mode));
    assert!(out.passed(), "{out}");
    assert!(
        out.witness(ACKED_TXN_LOST).is_none(),
        "{mode:?} must keep RPO=0:\n{out}"
    );
}

#[test]
fn at_nfr_8_a_vps_holds() {
    assert_holds(SyncMode::Vps);
}

#[test]
fn at_nfr_8_a_any1_holds() {
    assert_holds(SyncMode::Any1);
}

#[test]
fn at_nfr_8_a_any2_holds() {
    assert_holds(SyncMode::Any2);
}

#[test]
fn at_nfr_8_a_broken_vps_counterexample() {
    let out = check(ReplicationModel::new(SyncMode::Vps).broken());
    assert!(!out.passed(), "broken variant must fail:\n{out}");
    assert!(
        out.counterexample(RPO_ZERO).is_some() || out.counterexample(NEVER_DEGRADE).is_some(),
        "broken variant must break RPO=0 or never-degrade:\n{out}"
    );
}

#[test]
fn at_nfr_8_a_async_rpo_visible() {
    let out = check(ReplicationModel::new(SyncMode::Async));
    assert!(out.passed(), "{out}");
    assert!(
        out.witness(ACKED_TXN_LOST).is_some(),
        "async must show an acked txn can be lost:\n{out}"
    );
}
