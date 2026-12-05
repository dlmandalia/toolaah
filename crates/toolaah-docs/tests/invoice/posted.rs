//! Posted rows untouched (FR-154; txn.md §3: posted ledger, sheet, settlement and DN amounts are
//! never written).

use toolaah_docs::invoice::{PLANS, sql};

use crate::confirm::{TOKEN, run, seeded, ui};
use crate::lint::{Mode, classify};

#[test]
fn invoice_posted_untouched_after_confirm() {
    let store = seeded();
    store.update_inv(82, |r| r.sheet_posted = true);
    run(&store, &ui(82, 83, Some(TOKEN))).unwrap();
    for (table, mode) in store.log() {
        if matches!(mode, Mode::Insert | Mode::Update) {
            assert!(
                ["invoice", "note", "invoice_adjust", "outbox"].contains(&table.as_str()),
                "write to {table}"
            );
        }
        if ["ledger_head", "settlement", "event"].contains(&table.as_str()) {
            assert!(
                matches!(mode, Mode::ForShare | Mode::ForUpdate),
                "{table} written"
            );
        }
    }
    // The sheet is touched only through the outbox row, never written in the txn.
    assert!(!store.log().iter().any(|(t, _)| t.contains("sheet")));
}

#[test]
fn invoice_posted_untouched_in_every_statement() {
    for plan in PLANS {
        for (arm, path) in plan.paths() {
            for s in path {
                let upper = s.to_ascii_uppercase();
                assert!(!upper.starts_with("DELETE"), "{} {arm}: {s}", plan.name);
                if let Some((table, Mode::Update)) = classify(s).unwrap() {
                    assert!(
                        ["invoice", "note"].contains(&table.as_str()),
                        "{} {arm}: UPDATE {table}",
                        plan.name
                    );
                }
            }
        }
    }
    // The only note write sets status and the pointer, never an amount.
    for col in ["amount_rupee", "qty", "paise"] {
        assert!(!sql::NOTE_ADJUST.contains(col), "NOTE_ADJUST writes {col}");
    }
    // Only the three CAS statements update invoice.
    let invoice_updates = [
        sql::INVOICE_FIRST_CURRENT_CAS,
        sql::INVOICE_SUPERSEDE_OLD_CAS,
        sql::INVOICE_CURRENT_NEW_CAS,
    ];
    for plan in PLANS {
        for (_, path) in plan.paths() {
            for s in path {
                if classify(s).unwrap() == Some(("invoice".to_owned(), Mode::Update)) {
                    assert!(invoice_updates.contains(&s));
                }
            }
        }
    }
}
