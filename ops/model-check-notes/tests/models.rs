//! The correct models hold every property; each broken variant is caught with a counterexample.

use model_check_notes::{Report, c2, check_c2, check_edit, check_handover, edit, handover};

fn assert_holds(reports: &[Report]) {
    for r in reports {
        print!("{r}");
        assert!(r.passed(), "{}: {r}", r.title());
        assert!(r.unique_states > 1, "{}: nothing explored", r.title());
    }
}

/// Asserts some report found a counterexample to `property`, with a non-empty path.
fn assert_caught(reports: &[Report], property: &str) {
    for r in reports {
        print!("{r}");
    }
    let hit = reports.iter().find(|r| r.violated(property));
    let r = hit.unwrap_or_else(|| panic!("no counterexample to [{property}]"));
    assert!(r.violations.iter().all(|v| !v.path.is_empty()));
}

/// G1 / txn §4: C-2 in fence -> series(Q) -> CAS -> insert order; old-open and ask-before-series
/// both fail.
#[test]
fn g1_c2_order() {
    assert_holds(&[check_c2(c2::Variant::Correct)]);
    let old_open = [check_c2(c2::Variant::OldOpen)];
    assert_caught(&old_open, c2::P_OLD_EXPIRED);
    assert_caught(&old_open, c2::P_ONE_NEW_ASK);
    let ask_first = [check_c2(c2::Variant::AskBeforeSeries)];
    assert_caught(&ask_first, c2::P_NO_DEADLOCK);
    assert_caught(&ask_first, c2::P_SERIES_BEFORE_ASK);
}

/// G2 / layout §2: the handover's recheck under `trade FOR SHARE` keeps delivered within the cut
/// qty; without it the checker finds delivered above qty.
#[test]
fn g2_handover_vs_cut() {
    assert_holds(&[check_handover(handover::Variant::Correct)]);
    let broken = [check_handover(handover::Variant::NoRecheck)];
    assert_caught(&broken, handover::P_DELIVERED_WITHIN_QTY);
    assert!(!broken[0].violated(handover::P_NO_TRADE_WRITE));
}

/// G11 / txn §2 step 4: two edits on one vN give one winner; with neither the ISSUED recheck nor
/// the partial unique, two ISSUED revisions are found.
#[test]
fn g11_two_edits_one_winner() {
    let correct = check_edit(edit::Variant::Correct);
    assert_eq!(correct.len(), 2, "one editor and two editors");
    assert_holds(&correct);
    let broken = check_edit(edit::Variant::NoRecheckNoUnique);
    assert_caught(&broken, edit::P_ONE_ISSUED);
    assert_caught(&broken, edit::P_ONE_WINNER);
}

/// G11-R / txn §2 step 6: a single edit always commits with no 23505; insert-before-supersede hits
/// 23505 even alone.
#[test]
fn g11r_single_edit_no_23505() {
    let correct = check_edit(edit::Variant::Correct);
    let single: Vec<Report> = correct
        .into_iter()
        .filter(|r| r.config == "one-editor")
        .collect();
    assert_eq!(single.len(), 1);
    assert_holds(&single);
    let broken = check_edit(edit::Variant::InsertFirst);
    let single: Vec<Report> = broken
        .into_iter()
        .filter(|r| r.config == "one-editor")
        .collect();
    assert_caught(&single, edit::P_NO_23505);
    assert_caught(&single, edit::P_ONE_WINNER);
}
