//! The correct query model holds every table §1/§2 property and reaches every `sometimes`
//! example; each query broken variant of table §4 fails the property it names, with a printed
//! counterexample path (`--nocapture`).

use model_check_query::{
    ALWAYS, BANNER, HANDOFF, NEVER_NEW_DEAD, NO_RESEND, ONE_ESCALATE, Outcome, SEEDED_RETRY,
    SOMETIMES, STAMP_AT_CLAIM, TAPPED, VIA_CLAIM, Variant, check,
};

/// Runs `variant` and asserts the checker found a counterexample path for `property`.
fn assert_caught(variant: Variant, property: &str) -> Outcome {
    assert_eq!(variant.caught_by(), Some(property));
    let out = check(variant);
    print!("{out}");
    assert!(
        out.failed(property),
        "{}: {property} not failed",
        variant.name()
    );
    let (_, path) = out
        .counterexamples
        .iter()
        .find(|(p, _)| *p == property)
        .unwrap();
    assert!(!path.is_empty());
    out
}

#[test]
fn correct_model_passes() {
    let out = check(Variant::Correct);
    print!("{out}");
    assert!(out.passed(), "{out}");
    assert_eq!(ALWAYS.len(), 9);
    assert_eq!(SOMETIMES.len(), 3);
    assert!(out.unique_states > 1_000);
}

#[test]
fn broken_generic_lease_expiry_requeues_to_new_fails() {
    assert_caught(Variant::GenericSweeperRequeue, NEVER_NEW_DEAD);
}

#[test]
fn broken_failed_handoff_leaves_new_fails() {
    assert_caught(Variant::HandoffFailLeavesNew, HANDOFF);
}

#[test]
fn broken_lease_starts_at_enqueue_fails() {
    assert_caught(Variant::LeaseAtEnqueue, STAMP_AT_CLAIM);
}

#[test]
fn broken_fail_with_unseeded_class_auto_retries_fails() {
    assert_caught(Variant::UnseededAutoRetry, SEEDED_RETRY);
}

#[test]
fn broken_empty_allowlist_retried_to_dead_fails() {
    assert_caught(Variant::EmptyAllowlistToDead, NEVER_NEW_DEAD);
}

#[test]
fn broken_banner_missing_on_3006_retry_fails() {
    assert_caught(Variant::BannerLostOn3006, BANNER);
}

#[test]
fn broken_second_escalate_key_same_ask_fails() {
    assert_caught(Variant::SecondEscalateKey, ONE_ESCALATE);
}

#[test]
fn broken_clerk_resend_from_held_or_unknown_fails() {
    assert_caught(Variant::ClerkResend, NO_RESEND);
}

#[test]
fn broken_auto_escalate_fails() {
    assert_caught(Variant::AutoEscalate, TAPPED);
}

#[test]
fn broken_direct_gowa_bypass_fails() {
    assert_caught(Variant::DirectGowa, VIA_CLAIM);
}

#[test]
fn broken_unlinked_outbox_id_auto_sends_fails() {
    assert_caught(Variant::UnlinkedAutoSend, VIA_CLAIM);
}
