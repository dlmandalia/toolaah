//! The correct invoice model holds every table §1/§3 property and reaches every `sometimes`
//! example; each invoice broken variant of table §4 fails a property it names, with a printed
//! counterexample path (`--nocapture`).

use model_check_invoice::{ALWAYS, Outcome, SOMETIMES, Variant, check};

/// Runs `variant` and asserts the checker found a counterexample for one of its named properties.
fn assert_caught(variant: Variant) -> Outcome {
    let out = check(variant);
    print!("{out}");
    let hit: Vec<_> = variant
        .caught_by()
        .iter()
        .filter(|p| out.failed(p))
        .collect();
    assert!(
        !hit.is_empty(),
        "{}: none of {:?} failed",
        variant.name(),
        variant.caught_by()
    );
    for (_, path) in out.counterexamples.iter().filter(|(p, _)| hit.contains(&p)) {
        assert!(!path.is_empty());
    }
    out
}

#[test]
fn correct_model_passes() {
    let out = check(Variant::Correct);
    print!("{out}");
    assert!(out.passed(), "{out}");
    assert_eq!(ALWAYS.len(), 8);
    assert_eq!(SOMETIMES.len(), 2);
    assert!(out.unique_states > 1_000);
}

#[test]
fn broken_two_first_current_same_live_key_fails() {
    assert_caught(Variant::FirstCurrentRace);
}

#[test]
fn broken_two_neither_key_first_current_fails() {
    assert_caught(Variant::NeitherKeyCurrent);
}

#[test]
fn broken_two_concurrent_confirms_fails() {
    assert_caught(Variant::ConfirmNoLock);
}

#[test]
fn broken_new_current_first_fails() {
    assert_caught(Variant::NewCurrentFirst);
}

#[test]
fn broken_is_current_status_drift_fails() {
    assert_caught(Variant::IsCurrentDrift);
}

#[test]
fn broken_duplicate_adjust_fails() {
    assert_caught(Variant::DupAdjust);
}

#[test]
fn broken_dn_pointer_rewritten_on_second_supersede_fails() {
    assert_caught(Variant::DnPointerRewrite);
}

#[test]
fn broken_auto_bind_from_fr156_prompt_fails() {
    assert_caught(Variant::AutoBind);
}

#[test]
fn broken_confirm_names_other_pair_than_token_fails() {
    assert_caught(Variant::TokenMismatchBinds);
}

#[test]
fn broken_posted_amount_rewritten_fails() {
    assert_caught(Variant::AmountRewrite);
}
