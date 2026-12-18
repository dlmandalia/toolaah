#![cfg(feature = "postgres")]
//! U2.00b: the M09 Postgres stores and `PgTradeService` against a real database
//! (`compose.test.yml --profile db`, `TOOLAAH_TEST_DB_URL`). Each test makes and drops its own schema.
// `Error` is >= 256 bytes by contract (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

mod cut;
mod db;
mod in_tx;
mod reallot;

use std::sync::Arc;

use toolaah_ports::{
    ErrorCode, FieldErr, PriceState, PricingType, ReallotState, Side, Source, Trade, TradePatch,
    TradeService, UnitQty,
};
use toolaah_trade::create::{CreateStore, NewTrade};
use toolaah_trade::fix_cancel::{CancelPlan, Dependent, FixCancelStore, FixLineRec, WriteOutcome};
use toolaah_trade::pg::PgTradeService;
use toolaah_trade::total_more::{SetQty, TotalMoreStore};
use toolaah_types::{Money, Qty, TradeId, Version};

use db::{PETI, Seed, TDS_BP, TestDb, TestLedger, body, ctx, dup_key_for, handle, test_db};

fn new_trade(b: toolaah_ports::TradeCreate, source: Source) -> NewTrade {
    NewTrade {
        body: b,
        price_state: PriceState::OpenUnpriced,
        source,
        src_msg_id: Some("wamid.1".into()),
    }
}

fn field(e: &toolaah_ports::Error) -> (String, String) {
    let f: &FieldErr = &e.fields[0];
    (f.path.to_string(), f.rule.to_string())
}

/// Asserts that `t` equals the stored row, column by column.
async fn assert_row(db: &TestDb, t: &Trade) {
    type Cols = (
        String,
        i32,
        String,
        String,
        String,
        i64,
        i64,
        i64,
        Option<i64>,
        Option<i64>,
        String,
    );
    let row: Cols = sqlx::query_as(
        "SELECT t.ref, t.version, t.side, t.pricing_type, t.trade_type, t.counterparty_id,
                t.commodity_id, t.qty, t.premium_paise, t.mcx_paise, c.base_unit
         FROM trade t JOIN commodity c ON c.id = t.commodity_id WHERE t.id = $1",
    )
    .bind(t.id.get())
    .fetch_one(&db.pool)
    .await
    .unwrap();
    let side = match t.side {
        Side::Buy => "buy",
        _ => "sell",
    };
    let pricing = match t.pricing_type {
        PricingType::FixedMcx => "FIXED_MCX",
        PricingType::UnfixedMcxLater => "UNFIXED_MCX_LATER",
        PricingType::Outright => "OUTRIGHT",
        _ => "SPOT_USD",
    };
    let want: Cols = (
        t.r#ref.clone(),
        t.version.get(),
        side.into(),
        pricing.into(),
        t.trade_type.clone(),
        t.counterparty_id.get(),
        t.commodity_id.get(),
        t.qty.value.e4(),
        t.premium_paise.map(Money::paise),
        t.mcx_paise.map(Money::paise),
        t.qty.unit_code.clone(),
    );
    assert_eq!(row, want);
}

// ---- create (criteria 4, 5, 6) -------------------------------------------------------------

#[tokio::test]
async fn pg_create_insert_assigns_serial_ref_tax_day_dup() {
    let Some(db) = test_db("create_happy").await else {
        return;
    };
    let ledger = Arc::new(TestLedger::default());
    let store = handle(&db, ledger.clone()).create_store(&ctx(Source::Wa));
    let seq0 = db.last_seq().await;

    let first = store.insert(new_trade(body(2), Source::Wa)).await.unwrap();
    assert_eq!(db.last_seq().await, seq0 + 1);
    let second = store.insert(new_trade(body(3), Source::Wa)).await.unwrap();

    assert_eq!(first.version, Version::new(1));
    assert_eq!(first.reallot_state, ReallotState::Pending);
    let want_ref = format!("T-{:04}", first.id.get());
    assert_eq!(first.r#ref, want_ref);
    type Cols = (
        i32,
        String,
        String,
        String,
        Vec<u8>,
        i32,
        i16,
        Option<i64>,
        String,
        String,
    );
    let row: Cols = sqlx::query_as(
        "SELECT serial, ref, tax_profile::text, trade_day::text, dup_key, version, dup_ord,
                qty_packages, source, src_msg_id
         FROM trade WHERE id = $1",
    )
    .bind(first.id.get())
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!(row.0, 1);
    assert_eq!(row.1, want_ref);
    assert_eq!(row.2, format!("{{\"tds_rate_bp\": {TDS_BP}}}"));
    assert_eq!(row.3, db::DAY);
    assert_eq!(row.4, dup_key_for(Qty::from_e4(2 * PETI)).to_vec());
    assert_eq!((row.5, row.6, row.7), (1, 0, None));
    assert_eq!((row.8.as_str(), row.9.as_str()), ("wa", "wamid.1"));
    let serial2: i32 = sqlx::query_scalar("SELECT serial FROM trade WHERE id = $1")
        .bind(second.id.get())
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(serial2, 2);
    assert_eq!(db.last_seq().await, seq0 + 2);

    let events = ledger.events.lock().unwrap().clone();
    assert_eq!(events.len(), 2);
    let e = &events[0];
    assert_eq!(e.action, "trade.create");
    assert_eq!(e.object_type, "trade");
    assert_eq!(e.object_id, first.id.get().to_string());
    assert_eq!(e.version, Version::new(1));
    assert_eq!(e.actor, "919800000001");
    assert_eq!(e.source, Source::Wa);
    assert_eq!(e.msg_id.as_deref(), Some("wamid.1"));
    assert!(e.before.is_none());
    assert!(e.after.as_deref().unwrap().contains(&want_ref));
    db.drop().await;
}

#[tokio::test]
async fn pg_create_dup_key_is_duplicate_held() {
    let Some(db) = test_db("create_dup").await else {
        return;
    };
    let store = handle(&db, Arc::new(TestLedger::default())).create_store(&ctx(Source::Wa));
    store.insert(new_trade(body(2), Source::Wa)).await.unwrap();
    let (n, seq) = (db.trade_count().await, db.last_seq().await);

    let err = store
        .insert(new_trade(body(2), Source::Wa))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::DuplicateHeld);
    assert_eq!(db.trade_count().await, n);
    assert_eq!(db.last_seq().await, seq);
    db.drop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pg_create_concurrent_inserts_get_distinct_serials() {
    let Some(db) = test_db("create_conc").await else {
        return;
    };
    let h = handle(&db, Arc::new(TestLedger::default()));
    let a = h.create_store(&ctx(Source::Ui));
    let b = h.create_store(&ctx(Source::Ui));
    let (ra, rb) = tokio::join!(
        tokio::spawn(async move { a.insert(new_trade(body(2), Source::Ui)).await }),
        tokio::spawn(async move { b.insert(new_trade(body(2), Source::Ui)).await }),
    );
    let (ra, rb) = (ra.unwrap().unwrap(), rb.unwrap().unwrap());
    let mut serials: Vec<i32> =
        sqlx::query_scalar("SELECT serial FROM trade WHERE id IN ($1, $2) ORDER BY serial")
            .bind(ra.id.get())
            .bind(rb.id.get())
            .fetch_all(&db.pool)
            .await
            .unwrap();
    serials.dedup();
    assert_eq!(serials, vec![1, 2]);
    db.drop().await;
}

#[tokio::test]
async fn pg_create_unknown_counterparty_is_validation() {
    let Some(db) = test_db("create_party").await else {
        return;
    };
    let store = handle(&db, Arc::new(TestLedger::default())).create_store(&ctx(Source::Wa));
    let seq = db.last_seq().await;
    let mut b = body(2);
    b.counterparty_id = toolaah_types::PartyId::new(999);
    let err = store.insert(new_trade(b, Source::Wa)).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Validation);
    assert_eq!(field(&err), ("counterparty_id".into(), "unknown".into()));

    let mut b = body(2);
    b.qty = UnitQty::new(Qty::from_e4(2 * PETI), "g");
    let err = store.insert(new_trade(b, Source::Wa)).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Validation);
    assert_eq!(field(&err).0, "qty.unit_code");

    assert_eq!(db.trade_count().await, 0);
    assert_eq!(db.last_seq().await, seq);
    db.drop().await;
}

#[tokio::test]
async fn pg_ledger_error_rolls_back_insert_and_set_qty() {
    let Some(db) = test_db("atomic").await else {
        return;
    };
    let id = db.seed_trade(Seed::unfixed()).await;
    let before = db.row_json(id).await;
    let failing = Arc::new(TestLedger {
        fail: true,
        ..TestLedger::default()
    });
    let h = handle(&db, failing);
    let seq = db.last_seq().await;

    let err = h
        .create_store(&ctx(Source::Wa))
        .insert(new_trade(body(2), Source::Wa))
        .await
        .unwrap_err();
    assert_eq!(err.detail, "test ledger failure");
    assert_eq!(db.trade_count().await, 1);

    let err = h
        .total_more_store(&ctx(Source::Wa))
        .set_qty(TradeId::new(id), Version::new(1), Qty::from_e4(3 * PETI), 3)
        .await
        .unwrap_err();
    assert_eq!(err.detail, "test ledger failure");
    assert_eq!(db.qty_version(id).await, (2 * PETI, Some(2), 1));
    assert_eq!(db.row_json(id).await, before);
    assert_eq!(db.last_seq().await, seq);
    db.drop().await;
}

// ---- TotalMoreStore (criterion 7) ----------------------------------------------------------

#[tokio::test]
async fn pg_total_more_read() {
    let Some(db) = test_db("tm_read").await else {
        return;
    };
    let store = handle(&db, Arc::new(TestLedger::default())).total_more_store(&ctx(Source::Wa));
    assert!(store.read(TradeId::new(404)).await.unwrap().is_none());

    let id = db.seed_trade(Seed::unfixed()).await;
    sqlx::query("UPDATE trade SET void = true WHERE id = $1")
        .bind(id)
        .execute(&db.pool)
        .await
        .unwrap();
    let got = store.read(TradeId::new(id)).await.unwrap().unwrap();
    assert!(got.void);
    assert_eq!(got.package_qty, Some(Qty::from_e4(PETI)));
    assert_eq!(got.trade.qty, UnitQty::new(Qty::from_e4(2 * PETI), "kg"));
    assert_eq!(got.trade.reallot_state, ReallotState::Done);

    let gold = db
        .seed_trade(Seed {
            commodity: 2,
            qty_packages: None,
            ..Seed::unfixed()
        })
        .await;
    let got = store.read(TradeId::new(gold)).await.unwrap().unwrap();
    assert!(!got.void);
    assert_eq!(got.package_qty, None);
    assert_eq!(got.trade.qty.unit_code, "g");
    db.drop().await;
}

#[tokio::test]
async fn pg_total_more_set_qty_and_stale() {
    let Some(db) = test_db("tm_setqty").await else {
        return;
    };
    let ledger = Arc::new(TestLedger::default());
    let store = handle(&db, ledger.clone()).total_more_store(&ctx(Source::Wa));
    let id = db.seed_trade(Seed::unfixed()).await;
    let seq = db.last_seq().await;

    let out = store
        .set_qty(TradeId::new(id), Version::new(1), Qty::from_e4(5 * PETI), 5)
        .await
        .unwrap();
    let SetQty::Updated(t) = out else {
        panic!("expected Updated, got {out:?}");
    };
    assert_eq!(t.version, Version::new(2));
    assert_eq!(t.reallot_state, ReallotState::Pending);
    assert_row(&db, &t).await;
    assert_eq!(db.qty_version(id).await, (5 * PETI, Some(5), 2));
    assert_eq!(db.last_seq().await, seq + 1);
    let e = ledger.events.lock().unwrap()[0].clone();
    assert_eq!(e.action, "trade.total");
    assert_eq!(e.version, Version::new(2));
    assert!(e.before.is_some() && e.after.is_some());

    let before = db.row_json(id).await;
    let out = store
        .set_qty(TradeId::new(id), Version::new(1), Qty::from_e4(7 * PETI), 7)
        .await
        .unwrap();
    assert_eq!(out, SetQty::Stale);
    let out = store
        .set_qty(
            TradeId::new(404),
            Version::new(1),
            Qty::from_e4(7 * PETI),
            7,
        )
        .await
        .unwrap();
    assert_eq!(out, SetQty::Stale);
    assert_eq!(db.row_json(id).await, before);
    assert_eq!(db.last_seq().await, seq + 1);
    db.drop().await;
}

#[tokio::test]
async fn pg_total_more_insert_leaves_source_untouched() {
    let Some(db) = test_db("tm_insert").await else {
        return;
    };
    let ledger = Arc::new(TestLedger::default());
    let store = handle(&db, ledger.clone()).total_more_store(&ctx(Source::Wa));
    let id = db.seed_trade(Seed::unfixed()).await;
    let before = db.row_json(id).await;
    let src = store.read(TradeId::new(id)).await.unwrap().unwrap().trade;

    let mut b = body(4);
    b.trade_type = src.trade_type.clone();
    let t = store.insert(b).await.unwrap();
    assert_ne!(t.id.get(), id);
    assert_eq!(t.version, Version::new(1));
    assert_eq!(t.r#ref, format!("T-{:04}", t.id.get()));
    assert_row(&db, &t).await;
    let (serial, price_state, source): (i32, String, String) =
        sqlx::query_as("SELECT serial, price_state, source FROM trade WHERE id = $1")
            .bind(t.id.get())
            .fetch_one(&db.pool)
            .await
            .unwrap();
    assert_eq!(serial, 2);
    assert_eq!(price_state, "OPEN_UNPRICED");
    assert_eq!(source, "wa");
    assert_eq!(db.row_json(id).await, before);
    assert_eq!(ledger.events.lock().unwrap()[0].action, "trade.more");
    db.drop().await;
}

// ---- FixCancelStore (criteria 8, 9, 10) ----------------------------------------------------

#[tokio::test]
async fn pg_fix_cancel_read_lists_live_dependents() {
    let Some(db) = test_db("fc_read").await else {
        return;
    };
    let store = handle(&db, Arc::new(TestLedger::default())).fix_cancel_store(&ctx(Source::Wa));
    assert!(store.read(TradeId::new(404)).await.unwrap().is_none());

    let id = db.seed_trade(Seed::unfixed()).await;
    let live = db.seed_allocation(id, "RELEASED", 1, 300_123).await;
    let _gone = db.seed_allocation(id, "REVERSED", 2, 299_000).await;
    let view = store.read(TradeId::new(id)).await.unwrap().unwrap();
    let delivered: i64 =
        sqlx::query_scalar("SELECT delivered_qty FROM trade_delivery_v WHERE trade_id = $1")
            .bind(id)
            .fetch_one(&db.pool)
            .await
            .unwrap();
    assert_eq!(view.delivered_qty, Qty::from_e4(delivered));
    assert_eq!(view.delivered_qty, Qty::from_e4(300_123));
    assert!(!view.void && !view.priced);
    assert_eq!(view.qty_packages, Some(2));
    assert_eq!((view.fixed_peti, view.cancelled_qty), (0, Qty::from_e4(0)));
    let allocs: Vec<&Dependent> = view
        .dependents
        .iter()
        .filter(|d| d.kind == "allocation")
        .collect();
    assert_eq!(allocs.len(), 1);
    assert_eq!((allocs[0].id, allocs[0].created_seq), (live, live));
    assert_eq!(
        view.dependents
            .iter()
            .filter(|d| d.kind == "receipt")
            .count(),
        2
    );
    db.drop().await;
}

#[tokio::test]
async fn pg_write_fix_whole_stale_and_part() {
    let Some(db) = test_db("fc_fix").await else {
        return;
    };
    let ledger = Arc::new(TestLedger::default());
    let store = handle(&db, ledger.clone()).fix_cancel_store(&ctx(Source::Wa));
    let id = db.seed_trade(Seed::unfixed()).await;
    let tid = TradeId::new(id);
    let line = FixLineRec {
        peti: Some(2),
        mcx_paise: Money::from_paise(9_100_000),
    };
    let seq = db.last_seq().await;
    let before = db.row_json(id).await;

    let err = store
        .write_fix(tid, Version::new(1), vec![line], false)
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Validation);
    assert_eq!(field(&err), ("lines".into(), "part_fix_unsupported".into()));
    let err = store
        .write_fix(tid, Version::new(1), vec![line, line], true)
        .await
        .unwrap_err();
    assert_eq!(field(&err), ("lines".into(), "part_fix_unsupported".into()));
    assert_eq!(db.row_json(id).await, before);

    let out = store
        .write_fix(tid, Version::new(1), vec![line], true)
        .await
        .unwrap();
    let WriteOutcome::Written(t) = out else {
        panic!("expected Written, got {out:?}");
    };
    assert_eq!(t.mcx_paise, Some(Money::from_paise(9_100_000)));
    assert_eq!(t.version, Version::new(2));
    assert_row(&db, &t).await;
    let state: String = sqlx::query_scalar("SELECT price_state FROM trade WHERE id = $1")
        .bind(id)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(state, "OPEN_PRICED");
    assert_eq!(db.last_seq().await, seq + 1);
    assert_eq!(ledger.events.lock().unwrap()[0].action, "trade.fix");

    let before = db.row_json(id).await;
    let out = store
        .write_fix(tid, Version::new(1), vec![line], true)
        .await
        .unwrap();
    assert_eq!(out, WriteOutcome::Stale);
    assert_eq!(db.row_json(id).await, before);
    assert_eq!(db.last_seq().await, seq + 1);
    db.drop().await;
}

#[tokio::test]
async fn pg_write_cancel_whole_stale_and_refused() {
    let Some(db) = test_db("fc_cancel").await else {
        return;
    };
    let ledger = Arc::new(TestLedger::default());
    let store = handle(&db, ledger.clone()).fix_cancel_store(&ctx(Source::Wa));
    let id = db.seed_trade(Seed::unfixed()).await;
    let tid = TradeId::new(id);
    let plan = |void: bool, unwind: Vec<Dependent>| CancelPlan {
        cancel_qty: Qty::from_e4(2 * PETI),
        void,
        unwind,
    };
    let seq = db.last_seq().await;
    let before = db.row_json(id).await;

    let err = store
        .write_cancel(tid, Version::new(1), plan(false, Vec::new()))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::ReleasedLocked);
    let dep = Dependent {
        kind: "allocation".into(),
        id: 1,
        created_seq: 1,
    };
    let err = store
        .write_cancel(tid, Version::new(1), plan(true, vec![dep]))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Validation);
    assert_eq!(field(&err), ("id".into(), "has_dependents".into()));
    assert_eq!(db.row_json(id).await, before);
    assert_eq!(db.last_seq().await, seq);

    let out = store
        .write_cancel(tid, Version::new(1), plan(true, Vec::new()))
        .await
        .unwrap();
    let WriteOutcome::Written(t) = out else {
        panic!("expected Written, got {out:?}");
    };
    assert_eq!(t.version, Version::new(2));
    let void: bool = sqlx::query_scalar("SELECT void FROM trade WHERE id = $1")
        .bind(id)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert!(void);
    assert_eq!(db.last_seq().await, seq + 1);
    assert_eq!(ledger.events.lock().unwrap()[0].action, "trade.cancel");

    let before = db.row_json(id).await;
    let out = store
        .write_cancel(tid, Version::new(1), plan(true, Vec::new()))
        .await
        .unwrap();
    assert_eq!(out, WriteOutcome::Stale);
    assert_eq!(db.row_json(id).await, before);
    assert_eq!(db.last_seq().await, seq + 1);
    db.drop().await;
}

// ---- PgTradeService (criterion 11) ---------------------------------------------------------

fn service(db: &TestDb, ledger: Arc<TestLedger>) -> Arc<dyn TradeService> {
    Arc::new(PgTradeService::new(handle(db, ledger)))
}

#[tokio::test]
async fn pg_service_create_fix_cancel_total_more() {
    let Some(db) = test_db("svc_flow").await else {
        return;
    };
    let ledger = Arc::new(TestLedger::default());
    let svc = service(&db, ledger.clone());
    let c = ctx(Source::Wa);

    let t = svc.create(&c, body(2)).await.unwrap();
    assert_row(&db, &t).await;
    assert_eq!(t.version, Version::new(1));

    let t = svc.total(&c, t.id, t.version, 3).await.unwrap();
    assert_row(&db, &t).await;
    assert_eq!(t.qty.value, Qty::from_e4(3 * PETI));
    assert_eq!(db.qty_version(t.id.get()).await, (3 * PETI, Some(3), 2));

    let t = svc
        .fix(&c, t.id, t.version, Money::from_paise(9_100_000))
        .await
        .unwrap();
    assert_row(&db, &t).await;
    assert_eq!(t.version, Version::new(3));

    let more = svc.more(&c, t.id, 1).await.unwrap();
    assert_row(&db, &more).await;
    assert_ne!(more.id, t.id);
    assert_eq!(more.qty.value, Qty::from_e4(PETI));

    let t = svc.cancel(&c, t.id, t.version).await.unwrap();
    assert_row(&db, &t).await;
    assert_eq!(t.version, Version::new(4));
    let actions: Vec<String> = ledger
        .events
        .lock()
        .unwrap()
        .iter()
        .map(|e| e.action.clone())
        .collect();
    assert_eq!(
        actions,
        [
            "trade.create",
            "trade.total",
            "trade.fix",
            "trade.more",
            "trade.cancel"
        ]
    );
    db.drop().await;
}

#[tokio::test]
async fn pg_service_edit_writes_one_field() {
    let Some(db) = test_db("svc_edit").await else {
        return;
    };
    let ledger = Arc::new(TestLedger::default());
    let svc = service(&db, ledger.clone());
    let c = ctx(Source::Ui);
    let id = db.seed_trade(Seed::unfixed()).await;
    let before: serde_like::Row = serde_like::row(&db, id).await;

    let mut p = TradePatch::default();
    p.premium_paise = Some(Money::from_paise(2_000));
    let t = svc
        .edit(&c, TradeId::new(id), Version::new(1), p)
        .await
        .unwrap();
    assert_eq!(t.version, Version::new(2));
    assert_eq!(t.premium_paise, Some(Money::from_paise(2_000)));
    assert_row(&db, &t).await;
    let after = serde_like::row(&db, id).await;
    let mut want = before.clone();
    want.1.0 = Some(2_000);
    want.1.6 = 2;
    assert_eq!(after, want);
    assert_eq!(ledger.events.lock().unwrap()[0].action, "trade.edit");

    // An empty patch writes nothing.
    let seq = db.last_seq().await;
    let same = svc
        .edit(&c, TradeId::new(id), Version::new(2), TradePatch::default())
        .await
        .unwrap();
    assert_eq!(same.version, Version::new(2));
    assert_eq!(db.last_seq().await, seq);

    // A non-base qty unit is refused.
    let mut p = TradePatch::default();
    p.qty = Some(UnitQty::new(Qty::from_e4(PETI), "g"));
    let err = svc
        .edit(&c, TradeId::new(id), Version::new(2), p)
        .await
        .unwrap_err();
    assert_eq!(field(&err).0, "qty.unit_code");
    db.drop().await;
}

#[tokio::test]
async fn pg_service_side_fix_new_serial_keeps_ref() {
    let Some(db) = test_db("svc_side").await else {
        return;
    };
    let ledger = Arc::new(TestLedger::default());
    let svc = service(&db, ledger.clone());
    let c = ctx(Source::Ui);
    let sells = db
        .seed_trade(Seed {
            side: "sell",
            ..Seed::unfixed()
        })
        .await;
    let _ = sells;
    let id = db.seed_trade(Seed::unfixed()).await;
    let r#ref: String = sqlx::query_scalar("SELECT ref FROM trade WHERE id = $1")
        .bind(id)
        .fetch_one(&db.pool)
        .await
        .unwrap();

    let t = svc
        .side_fix(&c, TradeId::new(id), Version::new(1), Side::Sell)
        .await
        .unwrap();
    assert_eq!(t.side, Side::Sell);
    assert_eq!(t.r#ref, r#ref);
    assert_eq!(t.version, Version::new(2));
    assert_row(&db, &t).await;
    let serial: i32 = sqlx::query_scalar("SELECT serial FROM trade WHERE id = $1")
        .bind(id)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(serial, 2);
    assert_eq!(ledger.events.lock().unwrap()[0].action, "trade.side_fix");

    // A side fix to the current side writes nothing.
    let seq = db.last_seq().await;
    let same = svc
        .side_fix(&c, TradeId::new(id), Version::new(2), Side::Sell)
        .await
        .unwrap();
    assert_eq!(same.version, Version::new(2));
    assert_eq!(db.last_seq().await, seq);
    db.drop().await;
}

#[tokio::test]
async fn pg_service_edit_side_fix_stale_and_not_found() {
    let Some(db) = test_db("svc_stale").await else {
        return;
    };
    let svc = service(&db, Arc::new(TestLedger::default()));
    let c = ctx(Source::Ui);
    let id = db.seed_trade(Seed::unfixed()).await;
    let before = db.row_json(id).await;
    let seq = db.last_seq().await;
    let mut p = TradePatch::default();
    p.trade_type = Some("INCOMPLETE".into());

    let err = svc
        .edit(&c, TradeId::new(id), Version::new(7), p.clone())
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::VersionStale);
    let err = svc
        .side_fix(&c, TradeId::new(id), Version::new(7), Side::Sell)
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::VersionStale);
    let err = svc
        .edit(&c, TradeId::new(404), Version::new(1), p)
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
    let err = svc
        .side_fix(&c, TradeId::new(404), Version::new(1), Side::Sell)
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
    assert_eq!(db.row_json(id).await, before);
    assert_eq!(db.last_seq().await, seq);
    assert_eq!(db.trade_count().await, 1);
    db.drop().await;
}

// ---- PgTrade::get, the read behind the api `trade_reader` (CR-115) -------------------------

#[tokio::test]
async fn pg_get_returns_current_version_and_not_found() {
    let Some(db) = test_db("get").await else {
        return;
    };
    let h = handle(&db, Arc::new(TestLedger::default()));
    let svc = PgTradeService::new(h.clone());
    let c = ctx(Source::Ui);
    let created = svc.create(&c, body(2)).await.unwrap();
    let edited = svc
        .fix(
            &c,
            created.id,
            created.version,
            Money::from_paise(9_100_000),
        )
        .await
        .unwrap();
    let seq = db.last_seq().await;

    let got = h.get(created.id).await.unwrap();
    assert_eq!(got.version, Version::new(2));
    assert_eq!(got.reallot_state, ReallotState::Done);
    assert_eq!(got.r#ref, edited.r#ref);
    assert_eq!(got.mcx_paise, Some(Money::from_paise(9_100_000)));
    assert_row(&db, &got).await;

    let err = h.get(TradeId::new(999_999)).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
    assert_eq!(err.code.num(), 1003);
    assert_eq!(db.last_seq().await, seq, "a read writes no event");
    db.drop().await;
}

// ---- SQL safety (criterion 12) -------------------------------------------------------------

#[tokio::test]
async fn pg_injection_text_is_stored_as_plain_text() {
    let Some(db) = test_db("sql_safety").await else {
        return;
    };
    const EVIL: &str = "x'); drop table trade; --";
    let ledger = Arc::new(TestLedger::default());
    let mut c = ctx(Source::Ui);
    c.actor = EVIL.into();
    let h = handle(&db, ledger.clone());

    let mut b = body(2);
    b.trade_type = EVIL.into();
    let row = h
        .create_store(&c)
        .insert(new_trade(b, Source::Ui))
        .await
        .unwrap();
    let stored: String = sqlx::query_scalar("SELECT trade_type FROM trade WHERE id = $1")
        .bind(row.id.get())
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(stored, EVIL);

    let mut p = TradePatch::default();
    p.trade_type = Some(EVIL.to_uppercase());
    let svc = PgTradeService::new(h);
    let t = svc.edit(&c, row.id, row.version, p).await.unwrap();
    assert_eq!(t.trade_type, EVIL.to_uppercase());
    assert_row(&db, &t).await;
    assert_eq!(db.trade_count().await, 1);
    assert!(
        ledger
            .events
            .lock()
            .unwrap()
            .iter()
            .all(|e| e.actor == EVIL)
    );
    db.drop().await;
}

/// The editable `trade` columns as plain values, to show an edit changed only one of them.
mod serde_like {
    use super::TestDb;

    /// (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, qty_packages),
    /// (premium_paise, mcx_paise, price_state, serial, ref, void, version).
    pub type Row = (
        (String, String, String, i64, i64, i64, Option<i64>),
        (Option<i64>, Option<i64>, String, i32, String, bool, i32),
    );
    type Flat = (
        String,
        String,
        String,
        i64,
        i64,
        i64,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        String,
        i32,
        String,
        bool,
        i32,
    );

    pub async fn row(db: &TestDb, id: i64) -> Row {
        let r: Flat = sqlx::query_as(
            "SELECT side, trade_type, pricing_type, counterparty_id, commodity_id, qty, qty_packages,
                    premium_paise, mcx_paise, price_state, serial, ref, void, version
             FROM trade WHERE id = $1",
        )
        .bind(id)
        .fetch_one(&db.pool)
        .await
        .unwrap();
        (
            (r.0, r.1, r.2, r.3, r.4, r.5, r.6),
            (r.7, r.8, r.9, r.10, r.11, r.12, r.13),
        )
    }
}
