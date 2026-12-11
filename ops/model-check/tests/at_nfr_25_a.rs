//! AT-NFR-25-a: dup_key race between two msg_ids.

use toolaah_model_check::check;
use toolaah_model_check::dupkey::{AT_MOST_ONE_TRADE, DupKeyModel, HOLD_AND_ASK};

#[test]
fn at_nfr_25_a() {
    let out = check(DupKeyModel::new());
    assert!(out.passed(), "{out}");
    assert!(out.witness(HOLD_AND_ASK).is_some(), "{out}");
}

#[test]
fn at_nfr_25_a_broken_counterexample() {
    let out = check(DupKeyModel::new().broken());
    assert!(!out.passed(), "broken variant must fail:\n{out}");
    assert!(out.counterexample(AT_MOST_ONE_TRADE).is_some(), "{out}");
}
