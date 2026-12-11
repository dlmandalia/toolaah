//! Sheet-mirror outbox row on confirm (txn.md §3, G4 R2-2; data.md §1 `uq_outbox_inv_sheet`).

use toolaah_docs::invoice::CONFIRM_UI_PLAN;

use crate::confirm::{TOKEN, run, seeded, ui};
use crate::support::{FakeStore, expected};

fn mirror_rows(store: &FakeStore) -> Vec<Option<String>> {
    store
        .outbox()
        .into_iter()
        .filter(|r| r.kind == "invoice_sheet_mirror")
        .map(|r| r.idem_key)
        .collect()
}

#[test]
fn invoice_sheet_mirror_when_posted() {
    let store = seeded();
    store.update_inv(82, |r| r.sheet_posted = true);
    run(&store, &ui(82, 83, Some(TOKEN))).unwrap();
    assert_eq!(mirror_rows(&store), [Some("82:83".to_owned())]);
    assert_eq!(
        store.log(),
        expected(&CONFIRM_UI_PLAN, "sheet_posted", true)
    );
}

#[test]
fn invoice_sheet_mirror_none_when_not_posted() {
    let store = seeded();
    run(&store, &ui(82, 83, Some(TOKEN))).unwrap();
    assert!(mirror_rows(&store).is_empty());
}

#[test]
fn invoice_sheet_mirror_replay_adds_no_row() {
    let store = seeded();
    store.update_inv(82, |r| r.sheet_posted = true);
    run(&store, &ui(82, 83, Some(TOKEN))).unwrap();
    run(&store, &ui(82, 83, Some(TOKEN))).unwrap();
    assert_eq!(mirror_rows(&store), [Some("82:83".to_owned())]);
}
