//! AT-NFR-16-a: claim lease / attempt_id race, incl. A27 release then take-over.

use toolaah_model_check::check;
use toolaah_model_check::race::{RaceModel, SINGLE_WINNER, SUPERSEDED_NEVER_COMMITS};

#[test]
fn at_nfr_16_a() {
    let out = check(RaceModel::new());
    assert!(out.passed(), "{out}");
    assert!(out.held.contains(&SINGLE_WINNER), "{out}");
    assert!(out.held.contains(&SUPERSEDED_NEVER_COMMITS), "{out}");
}

#[test]
fn at_nfr_16_a_broken_counterexample() {
    let out = check(RaceModel::new().broken());
    assert!(!out.passed(), "broken variant must fail:\n{out}");
    assert!(
        out.counterexample(SINGLE_WINNER).is_some(),
        "broken variant must break single-winner:\n{out}"
    );
}
