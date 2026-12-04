//! U2.30 tests: M09 `due_state` / `is_due` and `cut_qty` against an in-memory store (FR-124, FR-126).
// The port fixes `Error` (04-lld/00-error-codes §1, >= 256 bytes), as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod fake;

use fake::{Call, FakeStore, INJECTED, TRADE, block_on, kg, stub_tx};
use toolaah_ports::{Error, ErrorCode, IstDate};
use toolaah_trade::cut_qty::{
    AllocState, CutOutcome, DueState, LOCK_ALLOCATIONS_SQL, MAX_CUT_ROWS, REVERSE_ALLOCATIONS_SQL,
    cut_qty, due_state, is_due,
};
use toolaah_types::{AllocationId, Qty, TradeId, Version};

fn date(year: i32, month: u8, day: u8) -> IstDate {
    IstDate { year, month, day }
}

fn ids(raw: &[i64]) -> Vec<AllocationId> {
    raw.iter().map(|&id| AllocationId::new(id)).collect()
}

fn run(store: &FakeStore, cut: Qty) -> Result<CutOutcome, Error> {
    let mut tx = stub_tx();
    block_on(cut_qty(store, &mut tx, TRADE, cut))
}

fn assert_refused(store: &FakeStore, res: Result<CutOutcome, Error>, code: ErrorCode) -> Error {
    let err = res.expect_err("expected a refusal");
    assert_eq!(err.code, code, "{err}");
    assert_eq!(store.reverses(), 0, "no reverse_allocations call");
    assert_eq!(store.set_qtys(), 0, "no set_trade_qty call");
    err
}

/// `n` committed rows of `each` with ids 1..=n.
fn committed_rows(n: i64, each: Qty) -> Vec<(i64, AllocState, Qty)> {
    (1..=n)
        .map(|id| (id, AllocState::Committed, each))
        .collect()
}

// ---- due_state / is_due (FR-124) ----------------------------------------------------------

#[test]
fn at_fr_124_a_before_delivery_day_is_future() {
    let promised = Some(date(2026, 11, 30));
    let today = date(2026, 11, 27);
    assert_eq!(due_state(promised, today), DueState::Future);
    assert!(!is_due(promised, today));
    assert_eq!(DueState::Future.as_str(), "FUTURE");
}

#[test]
fn at_fr_124_b_on_or_after_delivery_day_is_due() {
    let promised = Some(date(2026, 11, 30));
    assert_eq!(due_state(promised, date(2026, 11, 30)), DueState::Due);
    assert!(is_due(promised, date(2026, 11, 30)));
    // A promised date already past is still due.
    assert_eq!(
        due_state(Some(date(2026, 11, 29)), date(2026, 11, 30)),
        DueState::Due
    );
    assert!(is_due(Some(date(2026, 11, 29)), date(2026, 11, 30)));
    // Year and month boundaries compare as dates.
    assert_eq!(
        due_state(Some(date(2026, 12, 31)), date(2027, 1, 1)),
        DueState::Due
    );
    assert_eq!(DueState::Due.as_str(), "DUE");
}

#[test]
fn at_fr_124_c_future_not_due_and_empty_date_is_hold_and_ask() {
    let today = date(2026, 11, 29);
    assert_eq!(due_state(Some(date(2026, 11, 30)), today), DueState::Future);
    assert_ne!(due_state(Some(date(2026, 11, 30)), today), DueState::Due);

    let hold = due_state(None, today);
    assert_eq!(hold, DueState::Hold);
    assert!(hold.needs_ask());
    assert_eq!(hold.as_str(), "HOLD");
    assert!(!is_due(None, today));

    assert!(!DueState::Due.needs_ask());
    assert!(!DueState::Future.needs_ask());
}

// ---- cut_qty (FR-126) ---------------------------------------------------------------------

#[test]
fn at_fr_126_d_partial_cut_uses_unallocated_first_and_keeps_remainder() {
    let store = FakeStore::new(kg(60), 3, &[(1, AllocState::Committed, kg(20))]);

    let out = run(&store, kg(35)).unwrap();

    assert_eq!(out.qty, kg(25));
    assert_eq!(out.version, Version::new(4));
    assert!(out.reversed.is_empty());
    assert_eq!(store.reverses(), 0);
    assert_eq!(
        store.calls(),
        vec![
            Call::Lock { trade: TRADE },
            Call::SetQty {
                trade: TRADE,
                expected: Version::new(3),
                qty: kg(25),
            },
        ]
    );
    assert_eq!(
        store.rows()[0].state,
        AllocState::Committed,
        "row untouched"
    );
    assert_eq!(store.qty(), kg(25));
}

#[test]
fn at_fr_126_d_partial_cut_reverses_newest_row_only() {
    let store = FakeStore::new(kg(60), 3, &committed_rows(2, kg(20)));

    let out = run(&store, kg(35)).unwrap();

    assert_eq!(out.qty, kg(25));
    assert_eq!(out.version, Version::new(4));
    assert_eq!(out.reversed, ids(&[2]));
    assert_eq!(store.reverses(), 1);
    assert_eq!(
        store.calls(),
        vec![
            Call::Lock { trade: TRADE },
            Call::Reverse { ids: ids(&[2]) },
            Call::SetQty {
                trade: TRADE,
                expected: Version::new(3),
                qty: kg(25),
            },
        ]
    );
    let rows = store.rows();
    assert_eq!(rows[0].state, AllocState::Committed);
    assert_eq!(rows[1].state, AllocState::Reversed);
}

#[test]
fn at_fr_126_d_skips_delivered_and_reversed_rows() {
    // 1 released (delivered), 2 billed, 3 already reversed, 4 preview.
    let store = FakeStore::new(
        kg(60),
        5,
        &[
            (1, AllocState::Released, kg(10)),
            (2, AllocState::Billed, kg(20)),
            (3, AllocState::Reversed, kg(20)),
            (4, AllocState::Preview, kg(20)),
        ],
    );

    // live = 50, new = 10: reverse 4 then 2; the released row stays.
    let out = run(&store, kg(50)).unwrap();

    assert_eq!(out.qty, kg(10));
    assert_eq!(out.reversed, ids(&[4, 2]));
    assert_eq!(store.rows()[0].state, AllocState::Released);
}

#[test]
fn at_fr_126_e_zero_or_negative_cut_is_validation_with_no_call() {
    for cut in [Qty::from_e4(0), Qty::from_e4(-1)] {
        let store = FakeStore::new(kg(60), 3, &committed_rows(1, kg(20)));
        assert_refused(&store, run(&store, cut), ErrorCode::Validation);
        assert!(store.calls().is_empty(), "no store call at all");
    }
}

#[test]
fn at_fr_126_e_cut_above_booked_qty_is_validation_with_zero_writes() {
    let store = FakeStore::new(kg(60), 3, &committed_rows(1, kg(20)));
    assert_refused(&store, run(&store, kg(61)), ErrorCode::Validation);
    assert_eq!(store.calls(), vec![Call::Lock { trade: TRADE }]);
    assert_eq!(store.qty(), kg(60));
    assert_eq!(store.version(), Version::new(3));
}

#[test]
fn at_fr_126_e_cut_below_delivered_is_released_locked_with_zero_writes() {
    let store = FakeStore::new(kg(60), 3, &[(1, AllocState::Released, kg(30))]);
    assert_refused(&store, run(&store, kg(35)), ErrorCode::ReleasedLocked);
    assert_eq!(store.writes(), 0);
    assert_eq!(store.qty(), kg(60));
    assert_eq!(store.rows()[0].state, AllocState::Released);
}

#[test]
fn cut_qty_down_to_exactly_delivered_is_allowed() {
    let store = FakeStore::new(
        kg(60),
        3,
        &[
            (1, AllocState::Released, kg(30)),
            (2, AllocState::Committed, kg(20)),
        ],
    );
    let out = run(&store, kg(30)).unwrap();
    assert_eq!(out.qty, kg(30));
    assert_eq!(out.reversed, ids(&[2]));
}

#[test]
fn cut_qty_row_cap_over_32_is_validation_with_zero_writes() {
    let store = FakeStore::new(kg(40), 2, &committed_rows(40, kg(1)));
    let err = assert_refused(&store, run(&store, kg(34)), ErrorCode::Validation);
    assert!(err.detail.contains("32"), "detail {:?}", err.detail);
    assert_eq!(store.calls(), vec![Call::Lock { trade: TRADE }]);
}

#[test]
fn cut_qty_row_cap_exactly_32_is_one_set_based_call() {
    assert_eq!(MAX_CUT_ROWS, 32);
    let store = FakeStore::new(kg(40), 2, &committed_rows(40, kg(1)));

    let out = run(&store, kg(32)).unwrap();

    let expected: Vec<i64> = (9..=40).rev().collect();
    assert_eq!(out.reversed, ids(&expected));
    assert_eq!(out.qty, kg(8));
    assert_eq!(store.reverses(), 1);
    assert_eq!(
        store.calls()[1],
        Call::Reverse {
            ids: ids(&expected)
        }
    );
}

#[test]
fn cut_qty_call_order_and_store_errors() {
    // VERSION_STALE from set_trade_qty comes back unchanged.
    let store = FakeStore::new(kg(60), 3, &committed_rows(2, kg(20)));
    store.set_stale();
    let err = run(&store, kg(35)).unwrap_err();
    assert_eq!(err.code, ErrorCode::VersionStale);
    assert_eq!(err.detail, "trade version moved");
    assert_eq!(
        store.calls(),
        vec![
            Call::Lock { trade: TRADE },
            Call::Reverse { ids: ids(&[2]) },
            Call::SetQty {
                trade: TRADE,
                expected: Version::new(3),
                qty: kg(25),
            },
        ]
    );

    // A short reverse count is INTERNAL and stops before set_trade_qty.
    let store = FakeStore::new(kg(60), 3, &committed_rows(2, kg(20)));
    store.set_short_reverse(1);
    let err = run(&store, kg(35)).unwrap_err();
    assert_eq!(err.code, ErrorCode::Internal);
    assert_eq!(store.set_qtys(), 0);

    // A lock failure is returned as it is, with no write.
    let store = FakeStore::new(kg(60), 3, &committed_rows(2, kg(20)));
    store.set_fail_lock();
    let err = run(&store, kg(35)).unwrap_err();
    assert_eq!(err.code, INJECTED);
    assert_eq!(store.writes(), 0);

    // A missing trade is NOT_FOUND from the store.
    let store = FakeStore::missing();
    let mut tx = stub_tx();
    let err = block_on(cut_qty(&store, &mut tx, TradeId::new(99), kg(1))).unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
    assert_eq!(store.writes(), 0);
}

#[test]
fn cut_qty_sql_constants_carry_the_lock_clauses() {
    assert!(LOCK_ALLOCATIONS_SQL.contains("FOR UPDATE"));
    assert!(LOCK_ALLOCATIONS_SQL.contains("ORDER BY"));
    assert!(LOCK_ALLOCATIONS_SQL.contains("trade_delivery_v"));
    assert!(REVERSE_ALLOCATIONS_SQL.contains("UPDATE allocation"));
    assert!(REVERSE_ALLOCATIONS_SQL.contains("REVERSED"));
    assert!(REVERSE_ALLOCATIONS_SQL.contains("ANY"));
    assert_eq!(REVERSE_ALLOCATIONS_SQL.matches("UPDATE").count(), 1);
}
