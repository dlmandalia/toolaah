//! `PgFutureGateStore`: the G13 scan and the single sell-trade read.

use toolaah_alloc::future_gate::{DeliveryStatus, FutureGateStore, GateTrade};
use toolaah_alloc::pg::PgFutureGateStore;
use toolaah_ports::IstDate;
use toolaah_types::TradeId;

use crate::support::{TODAY, World, sell, test_db};

fn date(day: u8) -> IstDate {
    IstDate {
        year: 2026,
        month: 12,
        day,
    }
}

fn gate(
    id: i64,
    promised: Option<IstDate>,
    pending: i64,
    status: DeliveryStatus,
    void: bool,
) -> GateTrade {
    GateTrade {
        id: TradeId::new(id),
        promised_date: promised,
        pending,
        status,
        void,
    }
}

#[tokio::test]
async fn pg_future_gate_due_sell_trades_happy() {
    let Some(db) = test_db("fg_due").await else {
        return;
    };
    let w = World::seed(&db).await;
    let due = db.trade(sell(w.usha, w.silver, 1, 600_000)).await;
    let mut today = sell(w.usha, w.silver, 2, 300_000);
    today.promised = Some("2026-12-05");
    let today = db.trade(today).await;
    // Part delivered: one 300 100 bar of 600 000 released.
    let part = db.trade(sell(w.mohan, w.silver, 3, 600_000)).await;
    let b1 = db.bar(w.silver, w.silver_receipt, 1, "S1", 300_100).await;
    db.allocation(b1, part, "RELEASED", false).await;
    // Not returned: future, HOLD, void, buy and delivered.
    let mut future = sell(w.usha, w.silver, 4, 300_000);
    future.promised = Some("2026-12-06");
    db.trade(future).await;
    let mut hold = sell(w.usha, w.silver, 5, 300_000);
    hold.promised = None;
    db.trade(hold).await;
    let mut void = sell(w.usha, w.silver, 6, 300_000);
    void.void = true;
    db.trade(void).await;
    let mut buy = sell(w.usha, w.silver, 7, 300_000);
    buy.side = "buy";
    db.trade(buy).await;
    let delivered = db.trade(sell(w.usha, w.silver, 8, 300_000)).await;
    let b2 = db.bar(w.silver, w.silver_receipt, 2, "S2", 300_000).await;
    db.allocation(b2, delivered, "RECEIVED", false).await;

    let got = PgFutureGateStore::new(db.pool.clone())
        .due_sell_trades(TODAY)
        .await
        .unwrap();

    assert_eq!(
        got,
        vec![
            gate(due, Some(date(1)), 600_000, DeliveryStatus::Open, false),
            gate(today, Some(date(5)), 300_000, DeliveryStatus::Open, false),
            gate(
                part,
                Some(date(1)),
                299_900,
                DeliveryStatus::PartDelivered,
                false
            ),
        ]
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_future_gate_due_sell_trades_empty() {
    let Some(db) = test_db("fg_due_empty").await else {
        return;
    };
    let w = World::seed(&db).await;
    let mut future = sell(w.usha, w.silver, 1, 300_000);
    future.promised = Some("2026-12-06");
    db.trade(future).await;

    let got = PgFutureGateStore::new(db.pool.clone())
        .due_sell_trades(TODAY)
        .await
        .unwrap();

    assert_eq!(got, vec![]);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_future_gate_sell_trade_found() {
    let Some(db) = test_db("fg_one").await else {
        return;
    };
    let w = World::seed(&db).await;
    let mut hold = sell(w.usha, w.silver, 1, 300_000);
    hold.promised = None;
    let hold = db.trade(hold).await;
    let mut void = sell(w.usha, w.silver, 2, 300_000);
    void.void = true;
    void.promised = Some("2026-12-20");
    let void = db.trade(void).await;
    let store = PgFutureGateStore::new(db.pool.clone());

    assert_eq!(
        store.sell_trade(TradeId::new(hold)).await.unwrap(),
        Some(gate(hold, None, 300_000, DeliveryStatus::Open, false))
    );
    assert_eq!(
        store.sell_trade(TradeId::new(void)).await.unwrap(),
        Some(gate(
            void,
            Some(date(20)),
            300_000,
            DeliveryStatus::Open,
            true
        ))
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_future_gate_sell_trade_none() {
    let Some(db) = test_db("fg_none").await else {
        return;
    };
    let w = World::seed(&db).await;
    let mut buy = sell(w.usha, w.silver, 1, 300_000);
    buy.side = "buy";
    let buy = db.trade(buy).await;
    let store = PgFutureGateStore::new(db.pool.clone());

    assert_eq!(store.sell_trade(TradeId::new(buy)).await.unwrap(), None);
    assert_eq!(store.sell_trade(TradeId::new(424_242)).await.unwrap(), None);
    db.drop_schema().await;
}
