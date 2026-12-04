//! U2.33 M16 `future_pack` tests: no packing-list part while a sale is not DUE (FR-124;
//! AT-FR-124-a, AT-FR-124-c; 04-lld/05-delta-v027-layout.md §1), DUE as the positive control.

use toolaah_do::future_pack::{DueState, missing_parts, pack_parts};
use toolaah_ports::DocKind;

#[test]
fn at_fr_124_a_future_no_packing_list() {
    // Sale promised 30-11, today 27-11 (fake clock): M09 hands M16 `Future`.
    let parts = pack_parts(DueState::Future);
    assert!(!parts.contains(&DocKind::PackingList));
    assert!(parts.is_empty());
}

#[test]
fn at_fr_124_a_hold_no_packing_list() {
    let parts = pack_parts(DueState::Hold);
    assert!(!parts.contains(&DocKind::PackingList));
    assert!(parts.is_empty());
}

#[test]
fn at_fr_124_c_future_zero_pack() {
    assert_eq!(pack_parts(DueState::Future), Vec::<DocKind>::new());
}

#[test]
fn due_emits_packing_list() {
    assert_eq!(
        pack_parts(DueState::Due),
        vec![DocKind::Do, DocKind::PackingList, DocKind::AuthorityLetter]
    );
}

#[test]
fn not_due_omission_not_missing() {
    assert!(missing_parts(DueState::Future, &[]).is_empty());
    assert!(missing_parts(DueState::Hold, &[]).is_empty());
}

#[test]
fn due_missing_packing_list_reported() {
    assert_eq!(
        missing_parts(DueState::Due, &[DocKind::Do, DocKind::AuthorityLetter]),
        vec![DocKind::PackingList]
    );
}
