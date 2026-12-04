//! The correct gate holds every property; each broken variant is caught with a counterexample.

use model_check_outbound::{Outcome, P1, P2, P3, P4, P5, P6, P8, PROPERTIES, Variant, check};

/// Runs `variant` and asserts the checker found a counterexample to one of `expected`.
fn assert_caught(variant: Variant, expected: &[&str]) -> Outcome {
    let out = check(variant);
    print!("{out}");
    assert!(!out.passed(), "{}: no property violated", variant.name());
    assert!(
        expected.iter().any(|p| out.violated(p)),
        "{}: expected one of {expected:?} violated",
        variant.name()
    );
    assert!(out.violations.iter().all(|(_, path)| !path.is_empty()));
    out
}

#[test]
fn correct_model_passes() {
    let out = check(Variant::Correct);
    print!("{out}");
    assert!(out.passed(), "{out}");
    assert_eq!(PROPERTIES.len(), 8);
    assert!(out.unique_states > 1_000);
}

#[test]
fn broken_cached_gate_read_fails() {
    assert_caught(Variant::CachedGateRead, &[P1, P5]);
}

#[test]
fn broken_kind_class_fails() {
    assert_caught(Variant::KindClass, &[P1, P5]);
}

#[test]
fn broken_local_replay_fails() {
    assert_caught(Variant::LocalReplay, &[P8]);
}

#[test]
fn broken_unknown_class_allowed_fails() {
    assert_caught(Variant::UnknownClassAllowed, &[P4]);
}

#[test]
fn broken_send_past_lease_fails() {
    assert_caught(Variant::SendPastLease, &[P3]);
}

#[test]
fn broken_outbox_then_claim_fails() {
    assert_caught(Variant::OutboxThenClaim, &[P6]);
}

#[test]
fn broken_auto_release_on_open_fails() {
    assert_caught(Variant::AutoReleaseOnOpen, &[P2]);
}

#[test]
fn broken_mislabeled_dest_class_fails() {
    assert_caught(Variant::MislabeledDestClass, &[P1, P5]);
}
