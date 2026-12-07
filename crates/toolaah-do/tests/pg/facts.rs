//! `PgDoFactsLookup::facts`: trades, allotment and the fail-closed invoice and collectors.

use toolaah_do::checks::{Allotment, DoFactsLookup, TradeFacts};
use toolaah_do::pg::{LOGISTICS_FIRM_SENTINEL, PgDoFactsLookup, TRADE_ISSUER_SENTINEL};
use toolaah_types::{BarId, Money, PartyId, Qty, TradeId, VaultId};

use crate::harness::test_db;

#[tokio::test]
async fn facts_reads_trades_and_live_allotment() {
    let Some(db) = test_db("facts").await else {
        return;
    };
    let party = db.seed_party().await;
    let t1 = db.seed_trade(party, "OPEN_PRICED", "{}").await;
    let t2 = db.seed_trade(party, "OPEN_PRICED", "{}").await;
    let b1 = db.seed_alloc(t2, 300_000, "COMMITTED").await;
    let b2 = db.seed_alloc(t1, 299_500, "BILLED").await;
    db.seed_alloc(t1, 100, "REVERSED").await;
    let lookup = PgDoFactsLookup::new(db.pool.clone());
    let got = lookup
        .facts(&[TradeId::new(t2), TradeId::new(t1)], VaultId::new(1))
        .await
        .unwrap();
    let trade = |id: i64| {
        TradeFacts::new(
            TradeId::new(id),
            true,
            TRADE_ISSUER_SENTINEL,
            PartyId::new(party),
            LOGISTICS_FIRM_SENTINEL,
        )
    };
    let mut trades = got.trades.clone();
    trades.sort_by_key(|t| t.trade_id);
    assert_eq!(trades, vec![trade(t1), trade(t2)]);
    assert_eq!(
        got.allotment,
        Some(Allotment::new(
            vec![BarId::new(b1), BarId::new(b2)],
            Qty::from_e4(599_500),
            // Per trade at 9001500 paise/kg: 300000 e4 is 270045000, 299500 e4 is 269594925.
            Some(Money::from_paise(539_639_925)),
        ))
    );
    assert_eq!((got.invoice, got.expected_collector, got.presented_collector), (None, None, None));
    db.drop_schema().await;
}

#[tokio::test]
async fn facts_unpriced_trade_without_live_allocation() {
    let Some(db) = test_db("facts_unpriced").await else {
        return;
    };
    let party = db.seed_party().await;
    let t = db.seed_trade(party, "OPEN_UNPRICED", "{}").await;
    db.seed_alloc(t, 100, "REVERSED").await;
    let lookup = PgDoFactsLookup::new(db.pool.clone());
    let got = lookup.facts(&[TradeId::new(t)], VaultId::new(1)).await.unwrap();
    assert_eq!(got.trades.len(), 1);
    assert!(!got.trades[0].price_fixed);
    assert_eq!(got.allotment, None);
    db.drop_schema().await;
}

#[tokio::test]
async fn facts_empty_for_unknown_or_void_trades() {
    let Some(db) = test_db("facts_empty").await else {
        return;
    };
    let party = db.seed_party().await;
    let t = db.seed_trade(party, "OPEN_PRICED", "{}").await;
    db.seed_alloc(t, 100, "COMMITTED").await;
    db.void_trade(t).await;
    let lookup = PgDoFactsLookup::new(db.pool.clone());
    let got = lookup
        .facts(&[TradeId::new(t), TradeId::new(t + 100)], VaultId::new(1))
        .await
        .unwrap();
    assert!(got.trades.is_empty());
    assert_eq!(got.invoice, None);
    db.drop_schema().await;
}
