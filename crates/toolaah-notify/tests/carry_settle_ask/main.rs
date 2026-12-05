//! U2.56 (M22): the carry-or-settle ask text posted to LKS Delivery on a final short (FR-56, FR-158,
//! FR-159; 04-lld/10-delta-v053-txn.md §3). Every test name starts with `carry_settle_ask_`, so
//! `cargo test -p toolaah-notify -- carry_settle_ask` selects them all.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

use toolaah_notify::carry_settle_ask::carry_settle_ask_text;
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
fn carry_settle_ask_golden_text() {
    assert_eq!(
        carry_settle_ask_text("Q-012", "S-0042", Qty::from_e4(2_000), "kg").unwrap(),
        "Q-012 Short on S-0042: 0.2 kg. Reply \"Q-012 carry\" or \"Q-012 settle\"."
    );
}

#[test]
fn carry_settle_ask_qty_trimmed_without_float() {
    let text = |e4| carry_settle_ask_text("Q-001", "B-7", Qty::from_e4(e4), "kg").unwrap();
    assert_eq!(
        text(12_500),
        "Q-001 Short on B-7: 1.25 kg. Reply \"Q-001 carry\" or \"Q-001 settle\"."
    );
    assert_eq!(
        text(70_000),
        "Q-001 Short on B-7: 7 kg. Reply \"Q-001 carry\" or \"Q-001 settle\"."
    );
    assert_eq!(
        text(1),
        "Q-001 Short on B-7: 0.0001 kg. Reply \"Q-001 carry\" or \"Q-001 settle\"."
    );
}

#[test]
fn carry_settle_ask_four_digit_q_no_kept() {
    assert_eq!(
        carry_settle_ask_text("Q-1234", "S-1", Qty::from_e4(10_000), "g").unwrap(),
        "Q-1234 Short on S-1: 1 g. Reply \"Q-1234 carry\" or \"Q-1234 settle\"."
    );
}

#[test]
fn carry_settle_ask_empty_ref_is_validation() {
    assert_validation(
        carry_settle_ask_text("Q-012", "", Qty::from_e4(2_000), "kg"),
        "trade_ref",
    );
    assert_validation(
        carry_settle_ask_text("Q-012", "  ", Qty::from_e4(2_000), "kg"),
        "trade_ref",
    );
}

#[test]
fn carry_settle_ask_non_positive_qty_is_validation() {
    assert_validation(
        carry_settle_ask_text("Q-012", "S-0042", Qty::from_e4(0), "kg"),
        "short_qty",
    );
    assert_validation(
        carry_settle_ask_text("Q-012", "S-0042", Qty::from_e4(-2_000), "kg"),
        "short_qty",
    );
}

#[test]
fn carry_settle_ask_empty_q_no_or_unit_is_validation() {
    assert_validation(
        carry_settle_ask_text("", "S-0042", Qty::from_e4(2_000), "kg"),
        "q_no",
    );
    assert_validation(
        carry_settle_ask_text("Q-012", "S-0042", Qty::from_e4(2_000), " "),
        "unit_code",
    );
}

#[test]
fn carry_settle_ask_text_capped_at_4096_bytes() {
    let long_ref = "R".repeat(4096);
    assert_validation(
        carry_settle_ask_text("Q-012", &long_ref, Qty::from_e4(2_000), "kg"),
        "text",
    );
}
