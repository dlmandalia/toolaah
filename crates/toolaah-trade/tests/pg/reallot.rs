//! CR-185 (D-665): every committed REST create, `more`, edit, `side_fix` and `total` writes one
//! `reallot` outbox row `{"trade_id", "version"}` in its save txn; a no-op patch, a stale or failed
//! save, `fix` and `cancel` write none. Each case runs on a fresh schema and prints `SKIP` without
//! `TOOLAAH_TEST_DB_URL`.

use std::sync::Arc;

use toolaah_ports::{ErrorCode, Side, Source, TradePatch, TradeService};
use toolaah_trade::pg::PgTradeService;
use toolaah_types::{Money, TradeId, Version};

use super::db::{Seed, TestDb, TestLedger, body, ctx, handle, test_db};

fn service(db: &TestDb, ledger: TestLedger) -> PgTradeService {
    PgTradeService::new(handle(db, Arc::new(ledger)))
}

fn failing() -> TestLedger {
    TestLedger {
        fail: true,
        ..TestLedger::default()
    }
}

#[tokio::test]
async fn cr185_create_writes_one_reallot_row() {
    let Some(db) = test_db("cr185_create").await else {
        return;
    };
    let svc = service(&db, TestLedger::default());
    let t = svc.create(&ctx(Source::Ui), body(2)).await.unwrap();
    assert_eq!(t.version, Version::new(1));
    assert_eq!(db.reallot_rows().await, [(t.id.get(), 1)]);
    db.drop().await;
}

#[tokio::test]
async fn cr185_edit_side_fix_total_more_write_one_row_each() {
    let Some(db) = test_db("cr185_versions").await else {
        return;
    };
    let svc = service(&db, TestLedger::default());
    let c = ctx(Source::Ui);
    let id = db.seed_trade(Seed::unfixed()).await;
    let tid = TradeId::new(id);

    let mut p = TradePatch::default();
    p.premium_paise = Some(Money::from_paise(2_000));
    let t = svc.edit(&c, tid, Version::new(1), p).await.unwrap();
    assert_eq!(t.version, Version::new(2));
    assert_eq!(db.reallot_rows().await, [(id, 2)], "edit");

    let t = svc.side_fix(&c, tid, t.version, Side::Sell).await.unwrap();
    assert_eq!(db.reallot_rows().await, [(id, 2), (id, 3)], "side_fix");

    let t = svc.total(&c, tid, t.version, 3).await.unwrap();
    assert_eq!(t.version, Version::new(4));
    assert_eq!(
        db.reallot_rows().await,
        [(id, 2), (id, 3), (id, 4)],
        "total"
    );

    let more = svc.more(&c, tid, 1).await.unwrap();
    assert_eq!(
        db.reallot_rows().await,
        [(id, 2), (id, 3), (id, 4), (more.id.get(), 1)],
        "more"
    );
    db.drop().await;
}

#[tokio::test]
async fn cr185_noop_and_stale_patch_write_none() {
    let Some(db) = test_db("cr185_noop").await else {
        return;
    };
    let svc = service(&db, TestLedger::default());
    let c = ctx(Source::Ui);
    let tid = TradeId::new(db.seed_trade(Seed::unfixed()).await);

    let same = svc
        .edit(&c, tid, Version::new(1), TradePatch::default())
        .await
        .unwrap();
    assert_eq!(same.version, Version::new(1));
    svc.side_fix(&c, tid, Version::new(1), Side::Buy)
        .await
        .unwrap();
    assert!(db.reallot_rows().await.is_empty(), "no-op patch");

    let mut p = TradePatch::default();
    p.premium_paise = Some(Money::from_paise(2_000));
    let err = svc.edit(&c, tid, Version::new(7), p).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::VersionStale);
    let err = svc.total(&c, tid, Version::new(7), 3).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::VersionStale);
    let mut p = TradePatch::default();
    p.qty = Some(toolaah_ports::UnitQty::new(
        toolaah_types::Qty::from_e4(1),
        "g",
    ));
    let err = svc.edit(&c, tid, Version::new(1), p).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Validation);
    assert!(db.reallot_rows().await.is_empty(), "stale or refused");
    db.drop().await;
}

#[tokio::test]
async fn cr185_failed_ledger_writes_none() {
    let Some(db) = test_db("cr185_ledger").await else {
        return;
    };
    let svc = service(&db, failing());
    let c = ctx(Source::Ui);
    let tid = TradeId::new(db.seed_trade(Seed::unfixed()).await);

    let err = svc.create(&c, body(2)).await.unwrap_err();
    assert_eq!(err.detail, "test ledger failure");
    let mut p = TradePatch::default();
    p.premium_paise = Some(Money::from_paise(2_000));
    let err = svc.edit(&c, tid, Version::new(1), p).await.unwrap_err();
    assert_eq!(err.detail, "test ledger failure");
    let err = svc.total(&c, tid, Version::new(1), 3).await.unwrap_err();
    assert_eq!(err.detail, "test ledger failure");
    assert!(db.reallot_rows().await.is_empty());
    db.drop().await;
}

#[tokio::test]
async fn cr185_fix_and_cancel_write_none() {
    let Some(db) = test_db("cr185_fix_cancel").await else {
        return;
    };
    let svc = service(&db, TestLedger::default());
    let c = ctx(Source::Ui);
    let tid = TradeId::new(db.seed_trade(Seed::unfixed()).await);

    let t = svc
        .fix(&c, tid, Version::new(1), Money::from_paise(9_100_000))
        .await
        .unwrap();
    assert_eq!(t.version, Version::new(2));
    let t = svc.cancel(&c, tid, t.version).await.unwrap();
    assert_eq!(t.version, Version::new(3));
    assert!(db.reallot_rows().await.is_empty());
    db.drop().await;
}
