//! `PgPathBStore`: `bars_by_no`, `open_sell_trades` and `save_pinned`.

use toolaah_alloc::path_b::{LiveAlloc, OpenTrade, PathBStore, StockBar};
use toolaah_alloc::pg::PgPathBStore;
use toolaah_ports::{ErrorCode, IstDate, MockTx, PlanLine, Tx};
use toolaah_types::{BarId, CommodityId, PartyId, TradeId};

use crate::support::{TODAY, TODAY_TEXT, World, begin, qty, sell, test_db};

fn line(bar: i64, trade: i64) -> PlanLine {
    PlanLine::new(BarId::new(bar), TradeId::new(trade), true)
}

#[tokio::test]
async fn pg_path_b_bars_by_no_happy() {
    let Some(db) = test_db("pb_bars").await else {
        return;
    };
    let w = World::seed(&db).await;
    let t1 = db.trade(sell(w.usha, w.silver, 1, 600_000)).await;
    let b1 = db.bar(w.silver, w.silver_receipt, 1, "SB-1", 300_100).await;
    let b2 = db.bar(w.silver, w.silver_receipt, 2, "SB-1", 300_200).await;
    db.bar(w.silver, w.silver_receipt, 3, "SB-10", 300_300)
        .await;
    db.allocation(b1, t1, "COMMITTED", false).await;
    db.allocation(b2, t1, "REVERSED", false).await;

    let bars = PgPathBStore::new(db.pool.clone())
        .bars_by_no("SB-1")
        .await
        .unwrap();

    assert_eq!(
        bars,
        vec![
            StockBar {
                id: BarId::new(b1),
                commodity_id: CommodityId::new(w.silver),
                weight: qty(300_100),
                live: Some(LiveAlloc {
                    trade_id: TradeId::new(t1),
                    holder: "Usha Jewellers".to_owned(),
                }),
            },
            StockBar {
                id: BarId::new(b2),
                commodity_id: CommodityId::new(w.silver),
                weight: qty(300_200),
                live: None,
            },
        ]
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_path_b_bars_by_no_empty() {
    let Some(db) = test_db("pb_bars_empty").await else {
        return;
    };
    let w = World::seed(&db).await;
    db.bar(w.silver, w.silver_receipt, 1, "SB-1", 300_100).await;

    let store = PgPathBStore::new(db.pool.clone());

    assert_eq!(store.bars_by_no("SB-2").await.unwrap(), vec![]);
    // Bound, never interpolated: SQL text in a bar number matches nothing.
    assert_eq!(store.bars_by_no("' OR '1'='1").await.unwrap(), vec![]);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_path_b_open_sell_trades_happy() {
    let Some(db) = test_db("pb_trades").await else {
        return;
    };
    let w = World::seed(&db).await;
    let t1 = db.trade(sell(w.usha, w.silver, 1, 600_000)).await;
    let mut hold = sell(w.usha, w.silver, 2, 300_000);
    hold.promised = None;
    hold.qty_packages = None;
    let t2 = db.trade(hold).await;
    let mut void = sell(w.usha, w.silver, 3, 300_000);
    void.void = true;
    db.trade(void).await;
    let mut buy = sell(w.usha, w.silver, 4, 300_000);
    buy.side = "buy";
    db.trade(buy).await;
    db.trade(sell(w.usha, w.gold, 5, 1_000_000)).await;
    db.trade(sell(w.mohan, w.silver, 6, 300_000)).await;
    let b1 = db.bar(w.silver, w.silver_receipt, 1, "SB-1", 300_100).await;
    db.allocation(b1, t1, "COMMITTED", false).await;

    let trades = PgPathBStore::new(db.pool.clone())
        .open_sell_trades(PartyId::new(w.usha), CommodityId::new(w.silver))
        .await
        .unwrap();

    let day = IstDate {
        year: 2026,
        month: 11,
        day: 30,
    };
    assert_eq!(
        trades,
        vec![
            OpenTrade {
                id: TradeId::new(t1),
                trade_day: day,
                serial: 1,
                qty_packages: Some(2),
                allocated_peti: 1,
            },
            OpenTrade {
                id: TradeId::new(t2),
                trade_day: day,
                serial: 2,
                qty_packages: None,
                allocated_peti: 0,
            },
        ]
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_path_b_open_sell_trades_empty() {
    let Some(db) = test_db("pb_trades_empty").await else {
        return;
    };
    let w = World::seed(&db).await;
    db.trade(sell(w.usha, w.silver, 1, 600_000)).await;

    let trades = PgPathBStore::new(db.pool.clone())
        .open_sell_trades(PartyId::new(w.usha), CommodityId::new(w.gold))
        .await
        .unwrap();

    assert_eq!(trades, vec![]);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_path_b_save_pinned_happy() {
    let Some(db) = test_db("pb_save").await else {
        return;
    };
    let w = World::seed(&db).await;
    let t1 = db.trade(sell(w.usha, w.silver, 1, 600_000)).await;
    let tg = db.trade(sell(w.usha, w.gold, 2, 1_000_000)).await;
    let b1 = db.bar(w.silver, w.silver_receipt, 1, "SB-1", 300_100).await;
    let b2 = db.bar(w.silver, w.silver_receipt, 2, "SB-2", 300_200).await;
    let g1 = db.bar(w.gold, w.gold_receipt, 1, "G1", 1_000_100).await;
    let store = PgPathBStore::new(db.pool.clone());

    let mut tx: Box<dyn Tx> = Box::new(begin(&db.pool).await);
    let ids = store
        .save_pinned(&mut tx, &[line(b2, t1), line(g1, tg), line(b1, t1)], TODAY)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let rows = db.allocation_rows().await;
    assert_eq!(rows.len(), 3);
    // Inserted in bar-id order, returned in lines order.
    let bars_by_id: Vec<i64> = rows.iter().map(|r| r.bar_id).collect();
    assert_eq!(bars_by_id, vec![b1, b2, g1]);
    let id_of = |bar: i64| rows.iter().find(|r| r.bar_id == bar).unwrap().id;
    let got: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    assert_eq!(got, vec![id_of(b2), id_of(g1), id_of(b1)]);
    for r in &rows {
        assert_eq!(r.state, "COMMITTED");
        assert!(r.pinned);
        assert_eq!(r.delivery_date, TODAY_TEXT);
    }
    let pkg = |bar: i64| rows.iter().find(|r| r.bar_id == bar).unwrap().package_qty;
    assert_eq!(pkg(b1), Some(300_000));
    assert_eq!(pkg(g1), None, "gold stamps NULL");
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_path_b_save_pinned_bar_allocated() {
    let Some(db) = test_db("pb_save_live").await else {
        return;
    };
    let w = World::seed(&db).await;
    let t1 = db.trade(sell(w.usha, w.silver, 1, 600_000)).await;
    let t2 = db.trade(sell(w.mohan, w.silver, 2, 600_000)).await;
    let b1 = db.bar(w.silver, w.silver_receipt, 1, "SB-1", 300_100).await;
    let b2 = db.bar(w.silver, w.silver_receipt, 2, "SB-2", 300_200).await;
    db.allocation(b2, t2, "BILLED", false).await;
    let store = PgPathBStore::new(db.pool.clone());

    let mut tx: Box<dyn Tx> = Box::new(begin(&db.pool).await);
    let got = store
        .save_pinned(&mut tx, &[line(b1, t1), line(b2, t1)], TODAY)
        .await;
    drop(tx);

    assert_eq!(got.unwrap_err().code, ErrorCode::BarAllocated);
    assert_eq!(db.allocations().await, 1, "no new allocation row");
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_path_b_save_pinned_empty() {
    let Some(db) = test_db("pb_save_empty").await else {
        return;
    };
    let mut tx: Box<dyn Tx> = Box::new(MockTx::new());

    let ids = PgPathBStore::new(db.pool.clone())
        .save_pinned(&mut tx, &[], TODAY)
        .await
        .unwrap();

    assert!(ids.is_empty());
    db.drop_schema().await;
}
