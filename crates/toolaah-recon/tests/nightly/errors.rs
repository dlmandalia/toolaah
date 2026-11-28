//! Typed errors, no partial list of flags, and zero writes on every failure point.

use std::sync::Arc;

use toolaah_ports::{Error, ErrorCode};
use toolaah_recon::nightly::{LotFigures, Nightly, PAGE};

use crate::{
    FakeStore, MockSheet, MockStore, block_on, excess, good_lot, key, sheet_diff, sheet_no_writes,
};

/// A Sheet mock that must not be called at all.
fn sheet_untouched() -> Arc<MockSheet> {
    let mut sheet = sheet_no_writes();
    sheet.expect_shadow_diff().never();
    Arc::new(sheet)
}

/// Runs the check and returns its error code; any `Ok` (a list of flags) fails the test.
fn code_of(nightly: Nightly<MockStore>) -> ErrorCode {
    match block_on(nightly.nightly()) {
        Ok(flags) => panic!("expected an error, got flags {flags:?}"),
        Err(e) => e.code,
    }
}

fn lot_page(from: u32, to: u32) -> Vec<LotFigures> {
    (from..=to)
        .map(|i| good_lot(&format!("L{i:05}"), 1))
        .collect()
}

#[test]
fn nightly_errors_typed_zero_writes() {
    // `lots_after` fails: its code comes back unchanged and nothing else runs.
    let mut store = MockStore::new();
    store
        .expect_lots_after()
        .times(1)
        .returning(|_, _| Err(Error::new(ErrorCode::QuorumLost, "replica lost")));
    store.expect_excess_after().never();
    assert_eq!(
        code_of(Nightly::new(store, sheet_untouched())),
        ErrorCode::QuorumLost
    );
}

#[test]
fn nightly_errors_typed_zero_writes_second_page_fails_after_mismatch() {
    let mut first = lot_page(1, PAGE);
    first[0].bar_count = 0;
    let mut store = MockStore::new();
    store
        .expect_lots_after()
        .withf(|after, _| after.is_none())
        .times(1)
        .return_once(move |_, _| Ok(first));
    store
        .expect_lots_after()
        .withf(|after, _| after.is_some())
        .times(1)
        .returning(|_, _| Err(Error::new(ErrorCode::Deadline, "read timed out")));
    store.expect_excess_after().never();
    assert_eq!(
        code_of(Nightly::new(store, sheet_untouched())),
        ErrorCode::Deadline
    );
}

#[test]
fn nightly_errors_typed_zero_writes_excess_fails() {
    let mut store = MockStore::new();
    store
        .expect_lots_after()
        .times(1)
        .returning(|_, _| Ok(vec![good_lot("LOT-A", 1)]));
    store
        .expect_excess_after()
        .times(1)
        .returning(|_, _| Err(Error::new(ErrorCode::Deadline, "read timed out")));
    assert_eq!(
        code_of(Nightly::new(store, sheet_untouched())),
        ErrorCode::Deadline
    );
}

#[test]
fn nightly_errors_typed_zero_writes_shadow_diff_fails_after_mismatches() {
    let mut bad = good_lot("LOT-A", 2);
    bad.recorded_count = 3;
    let (store, calls) = FakeStore::new(vec![bad], vec![excess(1, 1, 1, 2)]);
    let sheet = sheet_diff(Err(Error::new(ErrorCode::Internal, "sheet down")));
    let err = block_on(Nightly::new(store, sheet).nightly()).unwrap_err();
    assert_eq!(err.code, ErrorCode::Internal);
    assert_eq!(err.detail, "sheet down");
    // The fake saw only its two reads, once each.
    assert_eq!((calls.lots(), calls.excess()), (1, 1));
}

#[test]
fn nightly_errors_typed_zero_writes_lots_out_of_order() {
    for page in [
        vec![good_lot("LOT-B", 1), good_lot("LOT-A", 1)],
        vec![good_lot("LOT-A", 1), good_lot("LOT-A", 1)],
    ] {
        let mut store = MockStore::new();
        store
            .expect_lots_after()
            .times(1)
            .return_once(move |_, _| Ok(page));
        store.expect_excess_after().never();
        assert_eq!(
            code_of(Nightly::new(store, sheet_untouched())),
            ErrorCode::Internal
        );
    }
}

#[test]
fn nightly_errors_typed_zero_writes_page_not_after_cursor() {
    // The second page starts at the cursor (the same page again) or before it.
    for start in [PAGE, 1] {
        let mut store = MockStore::new();
        store
            .expect_lots_after()
            .withf(|after, _| after.is_none())
            .times(1)
            .returning(|_, _| Ok(lot_page(1, PAGE)));
        store
            .expect_lots_after()
            .withf(|after, _| after.is_some())
            .times(1)
            .returning(move |_, _| Ok(lot_page(start, start)));
        store.expect_excess_after().never();
        assert_eq!(
            code_of(Nightly::new(store, sheet_untouched())),
            ErrorCode::Internal
        );
    }
}

#[test]
fn nightly_errors_typed_zero_writes_excess_out_of_order() {
    let mut store = MockStore::new();
    store
        .expect_lots_after()
        .times(1)
        .returning(|_, _| Ok(vec![]));
    store
        .expect_excess_after()
        .times(1)
        .returning(|_, _| Ok(vec![excess(1, 2, 0, 0), excess(1, 1, 0, 0)]));
    assert_eq!(
        code_of(Nightly::new(store, sheet_untouched())),
        ErrorCode::Internal
    );

    // A second page that repeats the cursor pair.
    let full: Vec<_> = (1..=i64::from(PAGE)).map(|c| excess(1, c, 0, 0)).collect();
    let mut store = MockStore::new();
    store
        .expect_lots_after()
        .times(1)
        .returning(|_, _| Ok(vec![]));
    store
        .expect_excess_after()
        .withf(|after, _| after.is_none())
        .times(1)
        .return_once(move |_, _| Ok(full));
    store
        .expect_excess_after()
        .withf(|after, _| *after == Some(key(1, i64::from(PAGE))))
        .times(1)
        .returning(|_, _| Ok(vec![excess(1, i64::from(PAGE), 0, 0)]));
    assert_eq!(
        code_of(Nightly::new(store, sheet_untouched())),
        ErrorCode::Internal
    );
}
