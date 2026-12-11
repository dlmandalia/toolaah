//! Every rejection is a typed `VALIDATION` error and returns no text (04-lld/00-error-codes §1, §2).

use toolaah_notify::confirm::{
    BarChangeKind, InvoicedBarChange, accountant_note, confirmation, confirmations,
};
use toolaah_ports::Side;

use crate::{assert_validation, trade};

fn change(r: &str, kind: BarChangeKind, old: &str, new: Option<&str>) -> InvoicedBarChange {
    InvoicedBarChange {
        trade_ref: r.into(),
        kind,
        old_bar_no: old.into(),
        new_bar_no: new.map(Into::into),
    }
}

#[test]
fn confirm_errors_typed_zero_writes() {
    let ok = ["+911111111111"];

    assert_validation(confirmation(&trade(Side::Buy, "", 10_000, "kg")), "ref");
    assert_validation(confirmation(&trade(Side::Buy, "   ", 10_000, "kg")), "ref");
    assert_validation(
        confirmations(&trade(Side::Buy, " ", 10_000, "kg"), &ok),
        "ref",
    );
    assert_validation(confirmation(&trade(Side::Buy, "T-1", 0, "kg")), "qty.value");
    assert_validation(
        confirmation(&trade(Side::Buy, "T-1", -1, "kg")),
        "qty.value",
    );
    assert_validation(
        confirmation(&trade(Side::Buy, "T-1", 10_000, " ")),
        "qty.unit_code",
    );

    let t = trade(Side::Sell, "T-1", 10_000, "kg");
    assert_validation(
        confirmations(&t, &["+911111111111", "  ", "+912222222222"]),
        "numbers[1]",
    );

    let long = "R".repeat(5000);
    assert_validation(confirmation(&trade(Side::Buy, &long, 10_000, "kg")), "text");
    assert_validation(
        confirmations(&trade(Side::Buy, &long, 10_000, "kg"), &ok),
        "text",
    );

    assert_validation(
        accountant_note(&change(" ", BarChangeKind::Edit, "0042", None)),
        "trade_ref",
    );
    assert_validation(
        accountant_note(&change("T-1", BarChangeKind::Edit, "  ", None)),
        "old_bar_no",
    );
    assert_validation(
        accountant_note(&change("T-1", BarChangeKind::Swap, "0042", None)),
        "new_bar_no",
    );
    assert_validation(
        accountant_note(&change("T-1", BarChangeKind::Swap, "0042", Some(" "))),
        "new_bar_no",
    );
    assert_validation(
        accountant_note(&change("T-1", BarChangeKind::Edit, "0042", Some("0043"))),
        "new_bar_no",
    );
    let long_note = change(&long, BarChangeKind::Edit, "0042", None);
    assert_validation(accountant_note(&long_note), "text");
}
