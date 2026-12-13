//! `PgNightlyStore` (spec R6): lot pages byte-wise with cursor and limit, recorded figures that
//! mirror the bars, and excess pairs from the ledger and live allocations.

use toolaah_recon::nightly::{ExcessFigures, ExcessKey, LotFigures, NightlyStore};
use toolaah_recon::pg::PgNightlyStore;
use toolaah_types::{CommodityId, LegalEntityId, Qty};

use crate::harness::test_db;

fn lot(name: &str, count: u32, weight: i64, max_seq: i32) -> LotFigures {
    LotFigures {
        lot: name.to_owned(),
        recorded_count: count,
        recorded_weight: Qty::from_e4(weight),
        bar_count: count,
        bar_weight: Qty::from_e4(weight),
        min_seq: Some(1),
        max_seq: Some(max_seq),
    }
}

fn excess(le: i64, c: i64, ledger: i64, allocations: i64) -> ExcessFigures {
    ExcessFigures {
        legal_entity_id: LegalEntityId::new(le),
        commodity_id: CommodityId::new(c),
        ledger_balance: Qty::from_e4(ledger),
        from_allocations: Qty::from_e4(allocations),
    }
}

fn key(le: i64, c: i64) -> ExcessKey {
    ExcessKey {
        legal_entity_id: LegalEntityId::new(le),
        commodity_id: CommodityId::new(c),
    }
}

#[tokio::test]
async fn r6_lots_after_byte_order_cursor_limit() {
    let Some(db) = test_db("lots").await else {
        return;
    };
    db.seed_nightly().await;
    let store = PgNightlyStore::new(db.pool.clone());
    let b = lot("B-LOT", 2, 615_000, 2);
    let z = lot("Z-GAP", 2, 602_000, 3);
    let a = lot("a-lot", 1, 300_500, 1);

    // Byte-wise: "B-LOT" < "Z-GAP" < "a-lot" (a locale order would put "a-lot" first).
    assert_eq!(
        store.lots_after(None, 10).await.unwrap(),
        vec![b.clone(), z.clone(), a.clone()]
    );
    assert_eq!(store.lots_after(None, 2).await.unwrap(), vec![b, z.clone()]);
    assert_eq!(
        store.lots_after(Some("Z-GAP"), 2).await.unwrap(),
        vec![a.clone()]
    );
    assert_eq!(
        store.lots_after(Some("B-LOT"), 1).await.unwrap(),
        vec![z.clone()]
    );
    // Strictly after: a key between two lots ("Z" < "Z-GAP" < "a"), and the last lot.
    assert_eq!(store.lots_after(Some("Z"), 1).await.unwrap(), vec![z]);
    assert_eq!(store.lots_after(Some("Z-GAP~"), 5).await.unwrap(), vec![a]);
    assert_eq!(store.lots_after(Some("a-lot"), 10).await.unwrap(), vec![]);
    db.drop_schema().await;
}

#[tokio::test]
async fn r6_excess_after_ledger_against_live_allocations() {
    let Some(db) = test_db("excess").await else {
        return;
    };
    let s = db.seed_nightly().await;
    let store = PgNightlyStore::new(db.pool.clone());
    let all = vec![
        // Matching pair: 10000 + 5000 both sides.
        excess(s.le_a, 1, 15_000, 15_000),
        // Ledger-only pair: the allocation side is 0.
        excess(s.le_a, 2, 0, 0),
        // REVERSED allocation excluded: 0 against 0 (2000 if it counted).
        excess(s.le_b, 1, 0, 0),
        // Mismatch: ledger 700, allocations 300500 - 300000.
        excess(s.le_c, 1, 700, 500),
    ];
    assert_eq!(store.excess_after(None, 10).await.unwrap(), all);
    assert_eq!(
        store.excess_after(None, 2).await.unwrap(),
        all[..2].to_vec()
    );
    assert_eq!(
        store.excess_after(Some(key(s.le_a, 2)), 10).await.unwrap(),
        all[2..].to_vec()
    );
    assert_eq!(
        store.excess_after(Some(key(s.le_a, 1)), 1).await.unwrap(),
        all[1..2].to_vec()
    );
    assert_eq!(
        store.excess_after(Some(key(s.le_c, 1)), 10).await.unwrap(),
        vec![]
    );
    db.drop_schema().await;
}
