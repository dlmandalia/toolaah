//! The correct booking_post model holds P1-P14, EDGES and F8 and reaches every `sometimes`
//! example; each broken variant of table §3 fails the property it names.

use model_check_booking::{
    ALWAYS, EDGES, F8, Outcome, P9, P12, P13, P14, S_CLASSIFY_HELD, S_CONFLICT_DONE, S_DUP_ACKED,
    S_RECONFIRM, SOMETIMES, Variant, check,
};

/// Runs `variant` and asserts the checker reported `property` as failing: a counterexample path for
/// an `always` property, no example in the whole space for a `sometimes` one.
fn assert_caught(variant: Variant, property: &str) -> Outcome {
    assert_eq!(variant.caught_by(), Some(property));
    let out = check(variant);
    print!("{out}");
    assert!(
        out.failed(property),
        "{}: {property} not failed",
        variant.name()
    );
    if ALWAYS.contains(&property) {
        let (_, path) = out
            .counterexamples
            .iter()
            .find(|(p, _)| *p == property)
            .unwrap();
        assert!(!path.is_empty());
    }
    out
}

#[test]
fn correct_model_passes() {
    let out = check(Variant::Correct);
    print!("{out}");
    assert!(out.passed(), "{out}");
    assert_eq!(ALWAYS.len(), 16);
    assert_eq!(SOMETIMES.len(), 4);
    assert!(out.unique_states > 1_000);
}

#[test]
fn broken_uq_bp_dup_without_dropped_exclusion_fails() {
    assert_caught(Variant::UqDupNoDroppedExclusion, S_RECONFIRM);
}

#[test]
fn broken_acked_drop_fails() {
    assert_caught(Variant::AckedDrop, EDGES);
}

#[test]
fn broken_durable_new_fails() {
    assert_caught(Variant::DurableNew, EDGES);
}

#[test]
fn broken_l1_delete_reinsert_fails() {
    assert_caught(Variant::DeleteReinsert, P12);
}

#[test]
fn broken_l2_re_ack_to_acked_fails() {
    assert_caught(Variant::ReAckToAcked, P13);
}

#[test]
fn broken_l3_ask_before_booking_post_fails() {
    assert_caught(Variant::AskBeforeBookingPost, F8);
}

#[test]
fn broken_l4_classify_fail_leaves_sending_fails() {
    assert_caught(Variant::ClassifyFailLeavesSending, S_CLASSIFY_HELD);
}

#[test]
fn broken_l5_settings_adds_fail_class_fails() {
    assert_caught(Variant::SettingsAddsFailClass, P9);
}

#[test]
fn broken_l8_conflict_leaves_claimed_fails() {
    assert_caught(Variant::ConflictLeavesClaimed, S_CONFLICT_DONE);
}

#[test]
fn broken_l9_23505_to_500_fails() {
    assert_caught(Variant::DupTo500, S_DUP_ACKED);
}

#[test]
fn broken_r2_1_unknown_done_parent_sending_fails() {
    assert_caught(Variant::UnknownDoneParentSending, P14);
}

/// F8 reads the one order from `contracts/sql/lock_order.txt`.
#[test]
fn lock_order_is_the_contract_file() {
    let order = model_check_booking::lock_order();
    assert_eq!(order.first(), Some(&"msg_claim"));
    let pos = |t| order.iter().position(|x| *x == t).unwrap();
    assert!(pos("booking_post") < pos("trade"));
    assert!(pos("trade") < pos("ask"));
    assert!(pos("ask") < pos("outbox"));
    assert!(pos("outbox") < pos("ledger_head"));
}
