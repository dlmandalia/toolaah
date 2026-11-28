//! FR-88: tell the accountant in the WA group about an invoiced bar edit or swap (AT-FR-88-a).

use toolaah_notify::confirm::{BarChangeKind, InvoicedBarChange, accountant_note};

#[test]
fn at_fr_88_a_confirm_accountant_note_invoiced_swap_and_edit() {
    let swap = InvoicedBarChange {
        trade_ref: "T-0001".into(),
        kind: BarChangeKind::Swap,
        old_bar_no: "0042".into(),
        new_bar_no: Some("0043".into()),
    };
    assert_eq!(
        accountant_note(&swap).unwrap(),
        "Accountant: invoiced bar 0042 on trade T-0001 was swapped for bar 0043. Please correct the invoice."
    );

    let edit = InvoicedBarChange {
        trade_ref: "T-0001".into(),
        kind: BarChangeKind::Edit,
        old_bar_no: "0042".into(),
        new_bar_no: None,
    };
    assert_eq!(
        accountant_note(&edit).unwrap(),
        "Accountant: invoiced bar 0042 on trade T-0001 was edited. Please correct the invoice."
    );

    let padded = InvoicedBarChange {
        trade_ref: " T-0001 ".into(),
        kind: BarChangeKind::Swap,
        old_bar_no: " 0042".into(),
        new_bar_no: Some("0043 ".into()),
    };
    assert_eq!(
        accountant_note(&padded).unwrap(),
        accountant_note(&swap).unwrap()
    );
}
