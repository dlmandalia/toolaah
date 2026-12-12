//! CR-121 `PgTradeView`: FR-125 peti count and live allotted bars of one trade (sql/0003
//! `allocation.state <> 'REVERSED'`).

use sqlx::PgPool;
use toolaah_ports::{ErrorCode, UnitQty};
use toolaah_read::trade_view::{AllottedBar, PgTradeView};
use toolaah_types::{BarId, Qty, TradeId};

use crate::support::{NewTrade, commodity, seed_party, seed_trade, test_db};

/// A non-void regular sell trade of `qty` (1e-4 of the base unit).
async fn sell(pool: &PgPool, party: i64, commodity: i64, qty: i64, serial: i32) -> i64 {
    seed_trade(
        pool,
        NewTrade {
            party,
            side: "sell",
            trade_type: "regular",
            commodity,
            qty,
            promised: None,
            serial,
            reference: &format!("V-{serial}"),
            void: false,
        },
    )
    .await
}

/// A bar `lot`/1 of `weight` with `bar_no` (brand `B`, supplier `party`) on a new receipt for
/// `trade`.
async fn seed_bar(
    pool: &PgPool,
    trade: i64,
    party: i64,
    commodity: i64,
    lot: &str,
    bar_no: Option<&str>,
    weight: i64,
) -> i64 {
    let receipt: i64 = sqlx::query_scalar(
        "INSERT INTO receipt (trade_id, received_at) VALUES ($1, now()) RETURNING id",
    )
    .bind(trade)
    .fetch_one(pool)
    .await
    .unwrap();
    sqlx::query_scalar(
        "INSERT INTO bar (commodity_id, lot, seq, bar_no, weight, receipt_id, brand, \
         supplier_party_id) VALUES ($1, $2, 1, $3, $4, $5, 'B', $6) RETURNING id",
    )
    .bind(commodity)
    .bind(lot)
    .bind(bar_no)
    .bind(weight)
    .bind(receipt)
    .bind(party)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// An allocation of `bar` to `trade` in `state`.
async fn allocate(pool: &PgPool, bar: i64, trade: i64, state: &str) {
    sqlx::query(
        "INSERT INTO allocation (bar_id, trade_id, state, delivery_date) \
         VALUES ($1, $2, $3, date '2026-12-12')",
    )
    .bind(bar)
    .bind(trade)
    .bind(state)
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn pg_trade_view_peti_count_silver_and_gold() {
    let Some(db) = test_db("tv_peti").await else {
        return;
    };
    let party = seed_party(&db.pool, "P").await;
    let silver = commodity(&db.pool, "silver").await;
    let gold = commodity(&db.pool, "gold").await;
    let view = PgTradeView::new(db.pool.clone());
    for (serial, qty, want) in [(1, 300_000, 1), (2, 300_010, 2), (3, 9_550_000, 32)] {
        let t = sell(&db.pool, party, silver, qty, serial).await;
        let got = view.get(TradeId::new(t)).await.unwrap();
        assert_eq!(got.peti_count, Some(want), "qty {qty}");
        assert!(got.allotted_bars.is_empty());
    }
    let g = sell(&db.pool, party, gold, 1_000_000, 4).await;
    assert_eq!(view.get(TradeId::new(g)).await.unwrap().peti_count, None);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_trade_view_lists_live_bars_only() {
    let Some(db) = test_db("tv_bars").await else {
        return;
    };
    let party = seed_party(&db.pool, "P").await;
    let silver = commodity(&db.pool, "silver").await;
    let view = PgTradeView::new(db.pool.clone());
    let t = sell(&db.pool, party, silver, 900_000, 1).await;
    let id = TradeId::new(t);
    assert!(view.get(id).await.unwrap().allotted_bars.is_empty());

    let b1 = seed_bar(&db.pool, t, party, silver, "L1", Some("SB-1"), 301_234).await;
    let b2 = seed_bar(&db.pool, t, party, silver, "L2", None, 299_500).await;
    let b3 = seed_bar(&db.pool, t, party, silver, "L3", Some("SB-3"), 300_000).await;
    allocate(&db.pool, b1, t, "COMMITTED").await;
    allocate(&db.pool, b2, t, "COMMITTED").await;
    allocate(&db.pool, b3, t, "REVERSED").await;

    let got = view.get(id).await.unwrap();
    assert_eq!(got.peti_count, Some(3));
    assert_eq!(
        got.allotted_bars,
        vec![
            AllottedBar {
                bar_id: BarId::new(b1),
                bar_no: Some("SB-1".to_owned()),
                weight: UnitQty::new(Qty::from_e4(301_234), "kg"),
            },
            AllottedBar {
                bar_id: BarId::new(b2),
                bar_no: None,
                weight: UnitQty::new(Qty::from_e4(299_500), "kg"),
            },
        ]
    );
    assert!(
        !got.allotted_bars.iter().any(|b| b.bar_id == BarId::new(b3)),
        "REVERSED bar listed"
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_trade_view_unknown_id_is_not_found() {
    let Some(db) = test_db("tv_404").await else {
        return;
    };
    let view = PgTradeView::new(db.pool.clone());
    let err = view.get(TradeId::new(999_999)).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
    db.drop_schema().await;
}
