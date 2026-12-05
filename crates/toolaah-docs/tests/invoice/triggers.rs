//! Startup check `pg_trigger.tgenabled = 'O'` (data.md §4).

use toolaah_docs::invoice::{InvoiceError, REQUIRED_TRIGGERS, check_triggers, sql};

use crate::support::{FakeCatalog, block_on, stub_tx};

fn all(state: char) -> Vec<(String, char)> {
    REQUIRED_TRIGGERS
        .iter()
        .map(|n| ((*n).to_owned(), state))
        .collect()
}

fn check(rows: Vec<(String, char)>) -> Result<(), InvoiceError> {
    let (mut tx, _) = stub_tx();
    block_on(check_triggers(&FakeCatalog(rows), &mut tx))
}

#[test]
fn invoice_tgenabled_all_origin_ok() {
    assert_eq!(
        REQUIRED_TRIGGERS,
        [
            "trg_inv_transition",
            "trg_inv_current_parent",
            "trg_inv_no_cycle",
            "trg_inv_no_del",
            "trg_adjust_append",
            "trg_note_adjusted",
            "trg_note_adj_ref",
        ]
    );
    check(all('O')).unwrap();
    assert!(sql::TRIGGERS.contains("pg_trigger"));
    assert!(sql::TRIGGERS.contains("tgenabled"));
}

#[test]
fn invoice_tgenabled_disabled_or_replica_names_it() {
    for state in ['D', 'R', 'A'] {
        let mut rows = all('O');
        rows[2].1 = state;
        let err = check(rows).unwrap_err();
        assert_eq!(
            err,
            InvoiceError::Triggers(vec![format!("trg_inv_no_cycle tgenabled='{state}'")])
        );
        assert!(err.to_string().contains("trg_inv_no_cycle"));
    }
}

#[test]
fn invoice_tgenabled_missing_names_it() {
    let rows: Vec<_> = all('O')
        .into_iter()
        .filter(|(n, _)| n != "trg_note_adj_ref")
        .collect();
    let err = check(rows).unwrap_err();
    assert_eq!(
        err,
        InvoiceError::Triggers(vec!["trg_note_adj_ref missing".to_owned()])
    );
}

#[test]
fn invoice_tgenabled_names_every_bad_trigger() {
    let mut rows = all('O');
    rows[0].1 = 'D';
    rows.remove(4);
    let InvoiceError::Triggers(bad) = check(rows).unwrap_err() else {
        panic!("expected Triggers");
    };
    assert_eq!(
        bad,
        [
            "trg_inv_transition tgenabled='D'",
            "trg_adjust_append missing"
        ]
    );
    assert!(check(Vec::new()).is_err());
}
