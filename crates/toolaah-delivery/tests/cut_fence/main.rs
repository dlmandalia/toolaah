//! U2.30 tests: M18 `cut_fence` lock order and recheck against an in-memory store (FR-126).
// The port fixes `Error` (04-lld/00-error-codes §1, >= 256 bytes), as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod fake;

use fake::{Call, FakeStore, INJECTED, TRADE, block_on, stub_tx};
use toolaah_delivery::cut_fence::{
    ALLOC_LOCK_RECHECK_SQL, AllocState, FenceExpect, FenceRow, FenceSnapshot, TRADE_SHARE_SQL,
    cut_fence,
};
use toolaah_ports::{Error, ErrorCode};
use toolaah_types::{AllocationId, Qty, TradeId, Version};

const KG: i64 = 10_000;

/// A 60 kg trade at version 3: rows 1 released 20 kg, 2 and 3 committed 20 kg.
fn new_store() -> FakeStore {
    FakeStore::new(
        60 * KG,
        3,
        &[
            (1, AllocState::Released, 20 * KG),
            (2, AllocState::Committed, 20 * KG),
            (3, AllocState::Committed, 20 * KG),
        ],
    )
}

/// What the handover read before its transaction: rows 2 and 3 committed.
fn read_rows() -> [FenceRow; 2] {
    [
        FenceRow {
            id: AllocationId::new(2),
            state: AllocState::Committed,
        },
        FenceRow {
            id: AllocationId::new(3),
            state: AllocState::Committed,
        },
    ]
}

fn fence(
    store: &FakeStore,
    trade: TradeId,
    expect: &FenceExpect<'_>,
) -> Result<FenceSnapshot, Error> {
    let mut tx = stub_tx();
    block_on(cut_fence(store, &mut tx, trade, expect))
}

fn assert_locked(store: &FakeStore, expect: &FenceExpect<'_>) {
    let before = store.trade();
    let err = fence(store, TRADE, expect).expect_err("expected RELEASED_LOCKED");
    assert_eq!(err.code, ErrorCode::ReleasedLocked, "{err}");
    assert_eq!(store.trade(), before, "trade row (qty, version) unchanged");
}

#[test]
fn cut_fence_order_share_then_allocations_returns_snapshot() {
    let store = new_store();
    let rows = read_rows();
    let expect = FenceExpect {
        version: Version::new(3),
        delivered_peti: 1,
        rows: &rows,
    };

    let snap = fence(&store, TRADE, &expect).unwrap();

    assert_eq!(
        store.calls(),
        vec![
            Call::LockTradeShare { trade: TRADE },
            Call::LockAllocationsRecheck { trade: TRADE },
        ]
    );
    assert_eq!(snap.version, Version::new(3));
    assert_eq!(snap.delivered_peti, 1);
    assert_eq!(snap.delivered_qty, Qty::from_e4(20 * KG));
    assert_eq!(snap.rows.len(), 3);
    assert_eq!(store.trade(), (Qty::from_e4(60 * KG), Version::new(3)));
}

#[test]
fn cut_fence_order_share_lock_error_stops_before_allocations() {
    let store = new_store();
    store.set_fail_share();
    let rows = read_rows();
    let expect = FenceExpect {
        version: Version::new(3),
        delivered_peti: 1,
        rows: &rows,
    };

    let err = fence(&store, TRADE, &expect).unwrap_err();

    assert_eq!(err.code, INJECTED);
    assert_eq!(store.calls(), vec![Call::LockTradeShare { trade: TRADE }]);

    let missing = FakeStore::missing();
    let err = fence(&missing, TradeId::new(99), &expect).unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
    assert_eq!(missing.calls().len(), 1);
}

#[test]
fn cut_fence_recheck_stale_version_is_released_locked() {
    let store = new_store();
    store.bump_version();
    let rows = read_rows();
    let expect = FenceExpect {
        version: Version::new(3),
        delivered_peti: 1,
        rows: &rows,
    };
    assert_locked(&store, &expect);
}

#[test]
fn cut_fence_recheck_changed_delivered_peti_is_released_locked() {
    // Another handover released row 3 after this one read the trade.
    let store = new_store();
    store.set_state(3, AllocState::Released);
    let rows = [FenceRow {
        id: AllocationId::new(2),
        state: AllocState::Committed,
    }];
    let expect = FenceExpect {
        version: Version::new(3),
        delivered_peti: 1,
        rows: &rows,
    };
    assert_locked(&store, &expect);
}

#[test]
fn cut_fence_recheck_row_reversed_or_released_is_released_locked() {
    // A cut reversed row 3 (version kept equal so only the row state differs).
    let store = new_store();
    store.set_state(3, AllocState::Reversed);
    let rows = read_rows();
    let expect = FenceExpect {
        version: Version::new(3),
        delivered_peti: 1,
        rows: &rows,
    };
    assert_locked(&store, &expect);

    // Row 2 now released while the caller passes the matching peti count.
    let store = new_store();
    store.set_state(2, AllocState::Released);
    let expect = FenceExpect {
        version: Version::new(3),
        delivered_peti: 2,
        rows: &rows,
    };
    assert_locked(&store, &expect);
}

#[test]
fn cut_fence_recheck_missing_row_is_released_locked() {
    let store = new_store();
    store.remove_row(3);
    let rows = read_rows();
    let expect = FenceExpect {
        version: Version::new(3),
        delivered_peti: 1,
        rows: &rows,
    };
    assert_locked(&store, &expect);
}

#[test]
fn cut_fence_sql_constants_carry_the_lock_clauses() {
    assert!(TRADE_SHARE_SQL.contains("FOR SHARE"));
    assert!(!TRADE_SHARE_SQL.contains("FOR UPDATE"));
    assert!(!TRADE_SHARE_SQL.contains("UPDATE trade"));
    assert!(ALLOC_LOCK_RECHECK_SQL.contains("FOR UPDATE"));
    assert!(ALLOC_LOCK_RECHECK_SQL.contains("ORDER BY"));
    assert!(ALLOC_LOCK_RECHECK_SQL.contains("trade_delivery_v"));
}
