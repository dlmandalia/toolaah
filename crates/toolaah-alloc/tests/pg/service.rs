//! `PgAllocService` held as `Arc<dyn AllocService>`: `commit`, `reallot`, `path_b` and `impact`
//! against the DB. Ledger, excess, ingest, alias and units are port mocks.

use std::sync::Arc;

use toolaah_alloc::pg::PgAllocService;
use toolaah_ports::{
    AllocEngine, AllocService, AllotExtract, AllotLine, AllotRun, Commodity, ErrorCode,
    MockAliasMatcher, MockExcessLedger, MockIngest, MockLedger, MockUnits, Plan, PlanLine, Side,
    SolveErr, SolveInput, Source, TradePatch, UnitQty, WriteCtx,
};
use toolaah_types::{BarId, EventSeq, ExcessEntryId, Money, PartyId, Qty, TradeId, Version};

use crate::support::{Greedy, PoolDb, TODAY, TestDb, World, clock, qty, sell, test_db};

fn service(
    db: &TestDb,
    ingest: MockIngest,
    alias: MockAliasMatcher,
    units: MockUnits,
) -> Arc<dyn AllocService> {
    service_on(db, Arc::new(Greedy), ingest, alias, units)
}

fn service_on(
    db: &TestDb,
    engine: Arc<dyn AllocEngine>,
    ingest: MockIngest,
    alias: MockAliasMatcher,
    units: MockUnits,
) -> Arc<dyn AllocService> {
    let mut excess = MockExcessLedger::new();
    excess
        .expect_post()
        .returning(|_, _| Ok(ExcessEntryId::new(1)));
    let mut ledger = MockLedger::new();
    ledger
        .expect_append()
        .returning(|_, _| Ok(EventSeq::new(1)));
    Arc::new(PgAllocService::new(
        db.pool.clone(),
        Arc::new(PoolDb(db.pool.clone())),
        engine,
        Arc::new(excess),
        Arc::new(ledger),
        clock(),
        Arc::new(ingest),
        Arc::new(alias),
        Arc::new(units),
    ))
}

fn plain(db: &TestDb) -> Arc<dyn AllocService> {
    service(
        db,
        MockIngest::new(),
        MockAliasMatcher::new(),
        MockUnits::new(),
    )
}

fn ctx() -> WriteCtx {
    WriteCtx::new(Source::Ui, "ui")
}

fn lines(l: &[(i64, i64, bool)]) -> Vec<PlanLine> {
    l.iter()
        .map(|&(b, t, p)| PlanLine::new(BarId::new(b), TradeId::new(t), p))
        .collect()
}

#[tokio::test]
async fn pg_service_commit() {
    let Some(db) = test_db("svc_commit").await else {
        return;
    };
    let w = World::seed(&db).await;
    let t1 = db.trade(sell(w.usha, w.silver, 1, 600_000)).await;
    let b1 = db.bar(w.silver, w.silver_receipt, 1, "S1", 300_100).await;
    let b2 = db.bar(w.silver, w.silver_receipt, 2, "S2", 300_351).await;
    let svc = plain(&db);

    let plan = svc
        .commit(&ctx(), AllotRun::new(TODAY, PartyId::new(w.usha), 2))
        .await
        .unwrap();

    assert_eq!(plan.lines, lines(&[(b1, t1, false), (b2, t1, false)]));
    let rows = db.allocation_rows().await;
    assert_eq!(rows.len(), 2);
    for (r, bar) in rows.iter().zip([b1, b2]) {
        assert_eq!((r.bar_id, r.trade_id), (bar, t1));
        assert_eq!(r.state, "COMMITTED");
        assert_eq!(r.package_qty, Some(300_000));
    }
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_service_reallot() {
    let Some(db) = test_db("svc_reallot").await else {
        return;
    };
    let w = World::seed(&db).await;
    let t1 = db.trade(sell(w.usha, w.silver, 1, 300_000)).await;
    let b1 = db.bar(w.silver, w.silver_receipt, 1, "S1", 300_100).await;
    let b2 = db.bar(w.silver, w.silver_receipt, 2, "S2", 300_200).await;
    let a2 = db.allocation(b2, t1, "COMMITTED", false).await;
    db.outbox_reallot(t1, 1, "NEW").await;
    let svc = plain(&db);

    svc.reallot(TradeId::new(t1), Version::INITIAL)
        .await
        .unwrap();

    // The greedy solver prefers the lower bar id, so b2 is swapped for b1.
    let rows = db.allocation_rows().await;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].id, a2);
    assert_eq!(rows[0].state, "REVERSED");
    assert_eq!((rows[1].bar_id, rows[1].state.as_str()), (b1, "COMMITTED"));
    assert_eq!(db.trade_version(t1).await, 2);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_service_path_b() {
    let Some(db) = test_db("svc_path_b").await else {
        return;
    };
    let w = World::seed(&db).await;
    let t1 = db.trade(sell(w.usha, w.silver, 1, 600_000)).await;
    let b1 = db.bar(w.silver, w.silver_receipt, 1, "PB-1", 300_000).await;
    let mut ingest = MockIngest::new();
    ingest.expect_allot_extract().returning(|_| {
        let mut x = AllotExtract::default();
        x.allocations
            .push(AllotLine::new("Usha", "PB-1", Qty::from_e4(300_000)));
        Ok(x)
    });
    let usha = PartyId::new(w.usha);
    let mut alias = MockAliasMatcher::new();
    alias
        .expect_match_alias()
        .returning(move |t| Ok((t == "Usha").then_some(usha)));
    let mut units = MockUnits::new();
    units.expect_commodity().returning(|id| {
        Ok(Commodity::new(
            id,
            "silver",
            "Silver",
            "kg",
            Qty::from_e4(10),
            true,
            Version::INITIAL,
        ))
    });
    let svc = service(&db, ingest, alias, units);

    let plan = svc.path_b(&ctx(), vec![1, 2, 3]).await.unwrap();

    assert_eq!(plan.lines, lines(&[(b1, t1, true)]));
    let rows = db.allocation_rows().await;
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].bar_id, rows[0].trade_id), (b1, t1));
    assert!(rows[0].pinned);
    assert_eq!(rows[0].package_qty, Some(300_000));
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_service_impact() {
    let Some(db) = test_db("svc_impact").await else {
        return;
    };
    let w = World::seed(&db).await;
    let t1 = db.trade(sell(w.usha, w.silver, 1, 300_000)).await;
    let b1 = db.bar(w.silver, w.silver_receipt, 1, "S1", 300_100).await;
    let b2 = db.bar(w.silver, w.silver_receipt, 2, "S2", 300_200).await;
    let b3 = db.bar(w.silver, w.silver_receipt, 3, "S3", 300_300).await;
    db.allocation(b2, t1, "COMMITTED", true).await;
    db.allocation(b1, t1, "COMMITTED", false).await;
    let mut units = MockUnits::new();
    units
        .expect_convert()
        .withf(|q, to| q.unit_code == "g" && to == "kg")
        .returning(|q, _| Ok(Qty::from_e4(q.value.e4() / 1000)));
    let svc = service(&db, MockIngest::new(), MockAliasMatcher::new(), units);
    let rows_before = db.allocation_rows().await;
    let trades_before = db.trade_versions().await;

    let mut patch = TradePatch::default();
    patch.qty = Some(UnitQty::new(qty(900_000_000), "g"));
    patch.side = Some(Side::Sell);
    patch.premium_paise = Some(Money::from_paise(5));
    let got = svc.impact(TradeId::new(t1), patch).await.unwrap();

    assert_eq!(got.trade_id, TradeId::new(t1));
    let mut current = Plan::default();
    current.lines = lines(&[(b1, t1, false), (b2, t1, true)]);
    assert_eq!(got.current, current, "the live allocations, by bar id");
    // 90 kg after conversion from g: pin b2, then b1 and b3.
    assert_eq!(
        got.proposed.lines,
        lines(&[(b2, t1, true), (b1, t1, false), (b3, t1, false)])
    );
    assert_eq!(
        db.allocation_rows().await,
        rows_before,
        "impact writes nothing"
    );
    assert_eq!(db.trade_versions().await, trades_before);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_service_impact_not_found() {
    let Some(db) = test_db("svc_impact_nf").await else {
        return;
    };
    World::seed(&db).await;
    let svc = plain(&db);

    let got = svc
        .impact(TradeId::new(424_242), TradePatch::default())
        .await;

    let e = got.unwrap_err();
    assert_eq!(e.code, ErrorCode::NotFound);
    assert_eq!(e.code.num(), 1003);
    db.drop_schema().await;
}

/// `Greedy` behind M11's bar limit (CR-044): more than 128 bars is `TooMany`.
struct Limited;

impl AllocEngine for Limited {
    fn solve(&self, input: &SolveInput) -> Result<Plan, SolveErr> {
        if input.bars.len() > 128 {
            return Err(SolveErr::TooMany(u32::try_from(input.bars.len()).unwrap()));
        }
        Greedy.solve(input)
    }
}

#[tokio::test]
async fn pg_service_impact_over_128_free_bars_is_ok() {
    let Some(db) = test_db("svc_impact_cap").await else {
        return;
    };
    let w = World::seed(&db).await;
    let t1 = db.trade(sell(w.usha, w.silver, 1, 300_000)).await;
    let mut free = Vec::new();
    for seq in 1..=300 {
        free.push(
            db.bar(w.silver, w.silver_receipt, seq, &format!("S{seq}"), 300_100)
                .await,
        );
    }
    let svc = service_on(
        &db,
        Arc::new(Limited),
        MockIngest::new(),
        MockAliasMatcher::new(),
        MockUnits::new(),
    );

    let got = svc.impact(TradeId::new(t1), TradePatch::default()).await;

    let got = got.expect("impact is not VALIDATION over 128 free bars");
    assert_eq!(got.proposed.lines, lines(&[(free[0], t1, false)]));
    db.drop_schema().await;
}
