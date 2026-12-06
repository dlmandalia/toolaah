//! U2.63 (M22): the net `carry_settle` and `net_fix` ask texts posted to LKS Delivery (FR-163;
//! 04-lld/12-delta-v061-txn2.md §2, §4). Every test name starts with `net_ask_`, so
//! `cargo test -p toolaah-notify -- net_ask` selects them all.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

use toolaah_notify::net_ask::{net_carry_settle_ask_text, net_fix_ask_text};
use toolaah_ports::{Error, ErrorCode};
use toolaah_types::Qty;

fn assert_validation(r: Result<String, Error>, path: &str) {
    let e = r.expect_err("expected VALIDATION");
    assert_eq!(e.code, ErrorCode::Validation, "{e:?}");
    assert!(
        e.fields.iter().any(|f| f.path == path),
        "expected field {path} in {e:?}"
    );
}

#[test]
fn net_ask_carry_settle_golden_text() {
    assert_eq!(
        net_carry_settle_ask_text("Q-007", Qty::from_e4(2_000), 2, "kg").unwrap(),
        "Q-007 Net short 0.2 kg, 2 peti. Reply \"Q-007 carry\" or \"Q-007 settle\"."
    );
}

#[test]
fn net_ask_fix_golden_texts() {
    assert_eq!(
        net_fix_ask_text("Q-008", Qty::from_e4(12_500), 3, "kg", true).unwrap(),
        "Q-008 Net extra 1.25 kg, 3 peti. Reply to this message with MCX and premium, e.g. \"1,52,000 500\"."
    );
    assert_eq!(
        net_fix_ask_text("Q-009", Qty::from_e4(70_000), 1, "kg", false).unwrap(),
        "Q-009 Net short 7 kg, 1 peti. Reply to this message with MCX and premium, e.g. \"1,52,000 500\"."
    );
}

#[test]
fn net_ask_inputs_trimmed_and_qty_without_float() {
    assert_eq!(
        net_carry_settle_ask_text(" Q-010 ", Qty::from_e4(1), 4, " kg ").unwrap(),
        "Q-010 Net short 0.0001 kg, 4 peti. Reply \"Q-010 carry\" or \"Q-010 settle\"."
    );
    assert_eq!(
        net_fix_ask_text("Q-011", Qty::from_e4(10_010), 2, "kg", false).unwrap(),
        "Q-011 Net short 1.001 kg, 2 peti. Reply to this message with MCX and premium, e.g. \"1,52,000 500\"."
    );
}

#[test]
fn net_ask_validation() {
    let q = Qty::from_e4(2_000);
    assert_validation(net_carry_settle_ask_text("", q, 2, "kg"), "q_no");
    assert_validation(net_carry_settle_ask_text("  ", q, 2, "kg"), "q_no");
    assert_validation(net_carry_settle_ask_text("Q-1", q, 2, ""), "unit_code");
    assert_validation(
        net_carry_settle_ask_text("Q-1", Qty::from_e4(0), 2, "kg"),
        "qty",
    );
    assert_validation(
        net_carry_settle_ask_text("Q-1", Qty::from_e4(-5), 2, "kg"),
        "qty",
    );
    assert_validation(net_carry_settle_ask_text("Q-1", q, 0, "kg"), "petis");
    for extra in [true, false] {
        assert_validation(net_fix_ask_text("", q, 2, "kg", extra), "q_no");
        assert_validation(net_fix_ask_text("Q-1", q, 2, " ", extra), "unit_code");
        assert_validation(
            net_fix_ask_text("Q-1", Qty::from_e4(0), 2, "kg", extra),
            "qty",
        );
        assert_validation(net_fix_ask_text("Q-1", q, -1, "kg", extra), "petis");
    }
}

#[test]
fn net_ask_text_max_4096() {
    let long = "Q".repeat(4_100);
    assert_validation(
        net_carry_settle_ask_text(&long, Qty::from_e4(1), 1, "kg"),
        "text",
    );
    assert_validation(
        net_fix_ask_text("Q-1", Qty::from_e4(1), 1, &long, true),
        "text",
    );
}
