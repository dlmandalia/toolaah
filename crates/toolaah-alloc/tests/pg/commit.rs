//! `PgCommitStore`: `snapshot` reads, `save` through the `Tx` port.

use std::sync::Arc;

use toolaah_alloc::bar_cap::{CapHit, NARROW_BY_LOT};
use toolaah_alloc::commit::{
    BarMeta, CommitStore, Committer, NewAllocation, RunSnapshot, TradeVersion,
};
use toolaah_alloc::pg::PgCommitStore;
use toolaah_ports::{
    AllotRun, Error, ErrorCode, IstDate, MockAllocEngine, MockExcessLedger, MockLedger, MockTx,
    Plan, PlanLine, PriceState, Side, SolveBar, SolveTrade, Source, Tx, WriteCtx,
};
use toolaah_types::{
    BarId, CommodityId, EventSeq, ExcessEntryId, LegalEntityId, PartyId, TradeId, Version,
};

use crate::support::{
    Covering, PoolDb, RecordingCapLog, TODAY, TODAY_TEXT, TestDb, World, begin, clock, qty, sell,
    test_db,
};

const PETI: i64 = 300_000;

fn run(party: i64) -> AllotRun {
    AllotRun::new(TODAY, PartyId::new(party), 2)
}

fn solve_trade(id: i64, le: i64, serial: i32, q: i64) -> SolveTrade {
    SolveTrade::new(
        TradeId::new(id),
        Side::Sell,
        LegalEntityId::new(le),
        IstDate {
            year: 2026,
            month: 11,
            day: 30,
        },
        serial,
        qty(q),
        PriceState::OpenPriced,
    )
}

fn meta(bar: i64, commodity: i64, package: Option<i64>) -> BarMeta {
    BarMeta {
        bar_id: BarId::new(bar),
        commodity_id: CommodityId::new(commodity),
        package_qty: qty(package.unwrap_or(0)),
        commodity_package_qty: package.map(qty),
    }
}

fn row(bar: i64, trade: i64, version: i32, package: Option<i64>) -> NewAllocation {
    NewAllocation {
        bar_id: BarId::new(bar),
        trade_id: TradeId::new(trade),
        pinned: false,
        delivery_date: TODAY,
        trade_version: Version::new(version),
        package_qty: package.map(qty),
    }
}

fn code<T: std::fmt::Debug>(r: Result<T, Error>) -> ErrorCode {
    r.unwrap_err().code
}

/// Saves `rows` in one txn and commits.
async fn save_commit(db: &TestDb, rows: &[NewAllocation]) -> Result<(), Error> {
    let store = PgCommitStore::new(db.pool.clone());
    let mut tx: Box<dyn Tx> = Box::new(begin(&db.pool).await);
    store.save(&mut tx, rows).await?;
    tx.commit().await
}

#[tokio::test]
async fn pg_commit_snapshot_happy() {
    let Some(db) = test_db("commit_snap").await else {
        return;
    };
    let w = World::seed(&db).await;
    let t1 = db.trade(sell(w.usha, w.silver, 1, 600_000)).await;
    let t2 = db.trade(sell(w.usha, w.silver, 2, 300_000)).await;
    // Excluded: HOLD, future, void, buy and another party's trade.
    let mut hold = sell(w.usha, w.silver, 3, 300_000);
    hold.promised = None;
    db.trade(hold).await;
    let mut future = sell(w.usha, w.silver, 4, 300_000);
    future.promised = Some("2026-12-10");
    db.trade(future).await;
    let mut void = sell(w.usha, w.silver, 5, 300_000);
    void.void = true;
    db.trade(void).await;
    let mut buy = sell(w.usha, w.silver, 6, 300_000);
    buy.side = "buy";
    db.trade(buy).await;
    let other = db.trade(sell(w.mohan, w.silver, 7, 300_000)).await;

    let b1 = db.bar(w.silver, w.silver_receipt, 1, "S1", 300_100).await;
    let b2 = db.bar(w.silver, w.silver_receipt, 2, "S2", 300_351).await;
    let b3 = db.bar(w.silver, w.silver_receipt, 3, "S3", 300_200).await;
    let b4 = db.bar(w.silver, w.silver_receipt, 4, "S4", 300_300).await;
    let b5 = db.bar(w.silver, w.silver_receipt, 5, "S5", 300_400).await;
    db.bar(w.gold, w.gold_receipt, 1, "G1", 1_000_000).await;
    db.allocation(b3, t2, "COMMITTED", false).await;
    db.allocation(b4, other, "COMMITTED", false).await;
    db.allocation(b5, other, "REVERSED", false).await;

    let snap = PgCommitStore::new(db.pool.clone())
        .snapshot(&run(w.usha))
        .await
        .unwrap();

    assert_eq!(
        snap.input.trades,
        vec![
            solve_trade(t1, w.le, 1, 600_000),
            solve_trade(t2, w.le, 2, 300_000)
        ]
    );
    assert_eq!(
        snap.input.pins,
        vec![PlanLine::new(BarId::new(b3), TradeId::new(t2), false)]
    );
    // Free bars (b4 is live on another trade, b5's allocation is reversed) plus the pinned bar.
    assert_eq!(
        snap.input.bars,
        vec![
            SolveBar::new(BarId::new(b1), qty(300_100)),
            SolveBar::new(BarId::new(b2), qty(300_351)),
            SolveBar::new(BarId::new(b3), qty(300_200)),
            SolveBar::new(BarId::new(b5), qty(300_400)),
        ]
    );
    assert_eq!(
        snap.bars,
        vec![
            meta(b1, w.silver, Some(PETI)),
            meta(b2, w.silver, Some(PETI)),
            meta(b3, w.silver, Some(PETI)),
            meta(b5, w.silver, Some(PETI)),
        ]
    );
    assert_eq!(
        snap.trades,
        vec![
            TradeVersion {
                trade_id: TradeId::new(t1),
                version: Version::INITIAL
            },
            TradeVersion {
                trade_id: TradeId::new(t2),
                version: Version::INITIAL
            },
        ]
    );
    assert_eq!(snap.not_due_until, None, "due candidates: no FR-124 date");
    db.drop_schema().await;
}

/// Usha with only future sells (and a HOLD sale): the earlier future date of two.
async fn seed_future_only(db: &TestDb, w: &World) {
    let mut later = sell(w.usha, w.silver, 1, 300_000);
    later.promised = Some("2026-12-20");
    db.trade(later).await;
    let mut sooner = sell(w.usha, w.silver, 2, 300_000);
    sooner.promised = Some("2026-12-10");
    db.trade(sooner).await;
    let mut hold = sell(w.usha, w.silver, 3, 300_000);
    hold.promised = None;
    db.trade(hold).await;
    db.bar(w.silver, w.silver_receipt, 1, "S1", 300_000).await;
}

#[tokio::test]
async fn pg_commit_snapshot_future_only_sets_not_due_until() {
    let Some(db) = test_db("commit_not_due").await else {
        return;
    };
    let w = World::seed(&db).await;
    seed_future_only(&db, &w).await;

    let snap = PgCommitStore::new(db.pool.clone())
        .snapshot(&run(w.usha))
        .await
        .unwrap();

    assert!(snap.input.trades.is_empty());
    assert_eq!(
        snap.not_due_until,
        Some(IstDate {
            year: 2026,
            month: 12,
            day: 10,
        })
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_commit_snapshot_hold_only_is_default() {
    let Some(db) = test_db("commit_hold_only").await else {
        return;
    };
    let w = World::seed(&db).await;
    let mut hold = sell(w.usha, w.silver, 1, 300_000);
    hold.promised = None;
    db.trade(hold).await;

    let snap = PgCommitStore::new(db.pool.clone())
        .snapshot(&run(w.usha))
        .await
        .unwrap();

    assert_eq!(snap, RunSnapshot::default());
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_commit_future_only_is_refused_with_zero_writes() {
    let Some(db) = test_db("commit_not_due_run").await else {
        return;
    };
    let w = World::seed(&db).await;
    seed_future_only(&db, &w).await;
    // `event` is not in the shared schema files; this test counts it, so it loads it here.
    let sql = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../contracts/sql/0010_event_ledger.sql"),
    )
    .unwrap();
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
        .execute(&db.pool)
        .await
        .unwrap();
    let mut engine = MockAllocEngine::new();
    engine.expect_solve().never();
    let mut excess = MockExcessLedger::new();
    excess.expect_post().never();
    let mut ledger = MockLedger::new();
    ledger.expect_append().never();

    let got = Committer::new(
        PgCommitStore::new(db.pool.clone()),
        Arc::new(PoolDb(db.pool.clone())),
        Arc::new(engine),
        Arc::new(excess),
        Arc::new(ledger),
        clock(),
    )
    .commit(&WriteCtx::new(Source::Ui, "ui"), run(w.usha))
    .await;

    let e = got.unwrap_err();
    assert_eq!(e.code, ErrorCode::Validation);
    assert_eq!(e.detail, "sale is not due until 2026-12-10 (FR-124)");
    assert_eq!(
        e.fields.first().map(|f| f.path.as_ref()),
        Some("date"),
        "{e:?}"
    );
    assert_eq!(db.count("SELECT count(*) FROM allocation").await, 0);
    assert_eq!(db.count("SELECT count(*) FROM excess_entry").await, 0);
    assert_eq!(db.count("SELECT count(*) FROM event").await, 0);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_commit_snapshot_gold_has_no_package() {
    let Some(db) = test_db("commit_gold").await else {
        return;
    };
    let w = World::seed(&db).await;
    db.trade(sell(w.usha, w.gold, 1, 1_000_000)).await;
    let g1 = db.bar(w.gold, w.gold_receipt, 1, "G1", 1_000_100).await;

    let snap = PgCommitStore::new(db.pool.clone())
        .snapshot(&run(w.usha))
        .await
        .unwrap();

    assert_eq!(snap.bars, vec![meta(g1, w.gold, None)]);
    assert_eq!(snap.bars[0].commodity_package_qty, None);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_commit_snapshot_empty() {
    let Some(db) = test_db("commit_empty").await else {
        return;
    };
    let w = World::seed(&db).await;
    db.bar(w.silver, w.silver_receipt, 1, "S1", 300_100).await;

    let snap = PgCommitStore::new(db.pool.clone())
        .snapshot(&run(w.usha))
        .await
        .unwrap();

    assert_eq!(snap, RunSnapshot::default());
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_commit_snapshot_mixed_commodity_is_validation() {
    let Some(db) = test_db("commit_mixed").await else {
        return;
    };
    let w = World::seed(&db).await;
    db.trade(sell(w.usha, w.silver, 1, 300_000)).await;
    db.trade(sell(w.usha, w.gold, 2, 1_000_000)).await;

    let got = PgCommitStore::new(db.pool.clone())
        .snapshot(&run(w.usha))
        .await;

    assert_eq!(code(got), ErrorCode::Validation);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_commit_save_happy() {
    let Some(db) = test_db("commit_save").await else {
        return;
    };
    let w = World::seed(&db).await;
    let t1 = db.trade(sell(w.usha, w.silver, 1, 600_000)).await;
    let tg = db.trade(sell(w.usha, w.gold, 2, 1_000_000)).await;
    let b1 = db.bar(w.silver, w.silver_receipt, 1, "S1", 300_100).await;
    let g1 = db.bar(w.gold, w.gold_receipt, 1, "G1", 1_000_100).await;
    let store = PgCommitStore::new(db.pool.clone());

    let mut tx: Box<dyn Tx> = Box::new(begin(&db.pool).await);
    let saved = store
        .save(&mut tx, &[row(b1, t1, 1, Some(PETI)), row(g1, tg, 1, None)])
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let rows = db.allocation_rows().await;
    assert_eq!(rows.len(), 2);
    let bars: Vec<BarId> = saved.iter().map(|s| s.bar_id).collect();
    assert_eq!(bars, vec![BarId::new(b1), BarId::new(g1)]);
    for (s, r) in saved.iter().zip(&rows) {
        assert_eq!(s.alloc_id.get(), r.id);
        assert_eq!(s.bar_id.get(), r.bar_id);
    }
    assert_eq!(rows[0].trade_id, t1);
    assert_eq!(rows[0].state, "COMMITTED");
    assert!(!rows[0].pinned);
    assert_eq!(rows[0].delivery_date, TODAY_TEXT);
    assert_eq!(rows[0].package_qty, Some(PETI));
    assert_eq!(rows[1].trade_id, tg);
    assert_eq!(rows[1].package_qty, None, "gold is written as NULL");
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_commit_save_stale_version() {
    let Some(db) = test_db("commit_stale").await else {
        return;
    };
    let w = World::seed(&db).await;
    let t1 = db.trade(sell(w.usha, w.silver, 1, 600_000)).await;
    let b1 = db.bar(w.silver, w.silver_receipt, 1, "S1", 300_100).await;
    let b2 = db.bar(w.silver, w.silver_receipt, 2, "S2", 300_100).await;
    db.exec("UPDATE trade SET version = 2 WHERE id = $1", t1)
        .await;

    let got = save_commit(
        &db,
        &[row(b1, t1, 1, Some(PETI)), row(b2, t1, 1, Some(PETI))],
    )
    .await;

    assert_eq!(code(got), ErrorCode::VersionStale);
    assert_eq!(ErrorCode::VersionStale.num(), 2001);
    assert_eq!(db.allocations().await, 0);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_commit_save_live_bar() {
    let Some(db) = test_db("commit_live").await else {
        return;
    };
    let w = World::seed(&db).await;
    let t1 = db.trade(sell(w.usha, w.silver, 1, 600_000)).await;
    let t2 = db.trade(sell(w.usha, w.silver, 2, 600_000)).await;
    let b1 = db.bar(w.silver, w.silver_receipt, 1, "S1", 300_100).await;
    let b2 = db.bar(w.silver, w.silver_receipt, 2, "S2", 300_100).await;
    db.allocation(b2, t2, "COMMITTED", false).await;

    // b1 is inserted first (bar-id order); the b2 clash rolls it back.
    let got = save_commit(
        &db,
        &[row(b2, t1, 1, Some(PETI)), row(b1, t1, 1, Some(PETI))],
    )
    .await;

    assert_eq!(code(got), ErrorCode::BarAllocated);
    assert_eq!(ErrorCode::BarAllocated.num(), 2003);
    assert_eq!(db.allocations().await, 1, "no new allocation row");
    db.drop_schema().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pg_commit_save_race_one_winner() {
    let Some(db) = test_db("commit_race").await else {
        return;
    };
    let w = World::seed(&db).await;
    let t1 = db.trade(sell(w.usha, w.silver, 1, 600_000)).await;
    let t2 = db.trade(sell(w.mohan, w.silver, 2, 600_000)).await;
    let b1 = db.bar(w.silver, w.silver_receipt, 1, "S1", 300_100).await;

    let (ra, rb) = ([row(b1, t1, 1, Some(PETI))], [row(b1, t2, 1, Some(PETI))]);
    let (a, b) = tokio::join!(save_commit(&db, &ra), save_commit(&db, &rb));

    let codes: Vec<Option<ErrorCode>> = [&a, &b]
        .iter()
        .map(|r| r.as_ref().err().map(|e| e.code))
        .collect();
    assert_eq!(
        codes.iter().filter(|c| c.is_none()).count(),
        1,
        "exactly one winner: {codes:?}"
    );
    assert!(codes.contains(&Some(ErrorCode::BarAllocated)), "{codes:?}");
    assert_eq!(db.allocations().await, 1);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_commit_save_empty() {
    let Some(db) = test_db("commit_save_empty").await else {
        return;
    };
    // A `MockTx` with no expectations panics on any statement.
    let mut tx: Box<dyn Tx> = Box::new(MockTx::new());

    let saved = PgCommitStore::new(db.pool.clone())
        .save(&mut tx, &[])
        .await
        .unwrap();

    assert!(saved.is_empty());
    db.drop_schema().await;
}

/// The M11 bar limit (CR-044): `SolveInput::bars` never holds more.
const LIMIT: usize = 128;

/// `n` silver bars of `w`, ascending id, with bar numbers from `from`.
async fn silver_bars(db: &TestDb, w: &World, from: i32, n: i32) -> Vec<i64> {
    let mut ids = Vec::new();
    for seq in from..from + n {
        ids.push(
            db.bar(w.silver, w.silver_receipt, seq, &format!("S{seq}"), 300_000)
                .await,
        );
    }
    ids
}

/// Commit snapshot of Usha's run with `pinned` bars pinned to one due trade and `free` free bars
/// seeded first (lower ids); asserts the bars, `BarMeta` and pins are the kept bars plus the
/// lowest-id free bars.
async fn commit_cap_case(name: &str, free: i32, pinned: i32, want_free: usize) {
    let Some(db) = test_db(name).await else {
        return;
    };
    let w = World::seed(&db).await;
    let t1 = db.trade(sell(w.usha, w.silver, 1, 600_000)).await;
    let free_ids = silver_bars(&db, &w, 1, free).await;
    let pin_ids = silver_bars(&db, &w, 10_000, pinned).await;
    for &b in &pin_ids {
        db.allocation(b, t1, "COMMITTED", true).await;
    }

    let snap = PgCommitStore::new(db.pool.clone())
        .snapshot(&run(w.usha))
        .await
        .unwrap();

    let mut want: Vec<i64> = free_ids.iter().copied().take(want_free).collect();
    want.extend(&pin_ids);
    want.sort_unstable();
    let got: Vec<i64> = snap.input.bars.iter().map(|b| b.id.get()).collect();
    assert_eq!(got, want);
    let metas: Vec<i64> = snap.bars.iter().map(|b| b.bar_id.get()).collect();
    assert_eq!(metas, want, "BarMeta holds the same capped set");
    let pins: Vec<PlanLine> = pin_ids
        .iter()
        .map(|&b| PlanLine::new(BarId::new(b), TradeId::new(t1), true))
        .collect();
    assert_eq!(snap.input.pins, pins);
    let free = usize::try_from(free).unwrap();
    let want_hit = (free > want_free).then_some(CapHit { free_bars: free });
    assert_eq!(
        snap.bar_cap, want_hit,
        "bar_cap reports the dropped free bars"
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_commit_cap_128_free_no_pins() {
    commit_cap_case("commit_cap_128", 128, 0, LIMIT).await;
}

#[tokio::test]
async fn pg_commit_cap_129_free_no_pins() {
    commit_cap_case("commit_cap_129", 129, 0, LIMIT).await;
}

#[tokio::test]
async fn pg_commit_cap_300_free_no_pins() {
    commit_cap_case("commit_cap_300", 300, 0, LIMIT).await;
}

#[tokio::test]
async fn pg_commit_cap_128_free_with_pins() {
    commit_cap_case("commit_cap_128p", 128, 3, LIMIT - 3).await;
}

#[tokio::test]
async fn pg_commit_cap_129_free_with_pins() {
    commit_cap_case("commit_cap_129p", 129, 3, LIMIT - 3).await;
}

#[tokio::test]
async fn pg_commit_cap_300_free_with_pins() {
    commit_cap_case("commit_cap_300p", 300, 3, LIMIT - 3).await;
}

#[tokio::test]
async fn pg_commit_cap_kept_over_limit_offers_no_free() {
    commit_cap_case("commit_cap_kept", 5, 129, 0).await;
}

/// CR-106: Usha's run (peti 2) over `light` free bars of 0.1 kg then `heavy` of 30 kg, solved by
/// `Covering` with a recording `CapLog`.
async fn commit_cap_hit_case(
    name: &str,
    light: i32,
    heavy: i32,
) -> Option<(Result<Plan, Error>, Vec<CapHit>)> {
    let db = test_db(name).await?;
    let w = World::seed(&db).await;
    db.trade(sell(w.usha, w.silver, 1, 600_000)).await;
    for seq in 1..=light + heavy {
        let weight = if seq <= light { 1_000 } else { 300_000 };
        db.bar(w.silver, w.silver_receipt, seq, &format!("S{seq}"), weight)
            .await;
    }
    let mut excess = MockExcessLedger::new();
    excess
        .expect_post()
        .returning(|_, _| Ok(ExcessEntryId::new(1)));
    let mut ledger = MockLedger::new();
    ledger
        .expect_append()
        .returning(|_, _| Ok(EventSeq::new(1)));
    let log = RecordingCapLog::default();
    let got = Committer::new(
        PgCommitStore::new(db.pool.clone()),
        Arc::new(PoolDb(db.pool.clone())),
        Arc::new(Covering),
        Arc::new(excess),
        Arc::new(ledger),
        clock(),
    )
    .with_cap_log(Arc::new(log.clone()))
    .commit(&WriteCtx::new(Source::Ui, "ui"), run(w.usha))
    .await;
    db.drop_schema().await;
    Some((got, log.hits()))
}

#[tokio::test]
async fn pg_commit_cap_hit_128_free_coverable_is_a_plan_and_no_log() {
    let Some((got, hits)) = commit_cap_hit_case("commit_hit_128", 0, 128).await else {
        return;
    };
    assert_eq!(got.unwrap().lines.len(), 2);
    assert_eq!(hits, Vec::new());
}

#[tokio::test]
async fn pg_commit_cap_hit_129_free_beyond_window_is_narrow_by_lot() {
    // The lowest 128 bars are light; only bar 129 could cover the run.
    let Some((got, hits)) = commit_cap_hit_case("commit_hit_129x", 128, 1).await else {
        return;
    };
    let e = got.unwrap_err();
    assert_eq!(e.code, ErrorCode::Validation);
    assert_eq!(e.detail, NARROW_BY_LOT);
    assert_eq!(hits, vec![CapHit { free_bars: 129 }]);
}

#[tokio::test]
async fn pg_commit_cap_hit_129_free_coverable_is_a_plan_and_logs() {
    let Some((got, hits)) = commit_cap_hit_case("commit_hit_129", 0, 129).await else {
        return;
    };
    assert_eq!(got.unwrap().lines.len(), 2);
    assert_eq!(hits, vec![CapHit { free_bars: 129 }]);
}
