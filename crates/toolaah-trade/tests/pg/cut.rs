//! CR-122: `PgCutStore` under `cut_qty` in a real `PgDb` txn, after the caller's `trade FOR UPDATE`
//! (05-delta-v027-txn §2 step 4). Each case runs on a fresh schema and prints `SKIP` without
//! `TOOLAAH_TEST_DB_URL`. The `PgDb` is single_node (`standbys_needed = 0`), as in the PC-only
//! product, so a standalone PG16 serves.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use toolaah_db::db::{DbConfig, PgDb};
use toolaah_ports::{Clock, Db, ErrorCode, IstDate, Mono, Param, Tx, UtcTime};
use toolaah_trade::cut_qty::{CutStore, cut_qty};
use toolaah_trade::pg::PgCutStore;
use toolaah_types::{AllocationId, Qty, TradeId, Version};

use super::db::{PETI, START, Seed, TestDb, test_db};

/// `PgDb`'s clock: fixed time, and its acquire timer never fires (the pool's own timeout rules).
struct WaitClock;

impl Clock for WaitClock {
    fn now_utc(&self) -> UtcTime {
        UtcTime::from_unix_micros(START)
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.now_utc())
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(Duration::ZERO)
    }

    fn sleep_until(&self, _deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        Box::pin(std::future::pending())
    }
}

/// A write txn on the test schema with `trade` `id` locked, as the M38 confirm holds it.
async fn locked_tx(db: &TestDb, id: i64) -> (PgDb, Box<dyn Tx>) {
    let mut cfg = DbConfig::new(db.scoped_url());
    cfg.standbys_needed = 0;
    let pg = PgDb::new(cfg, Arc::new(WaitClock)).unwrap();
    let mut tx = pg.tx().await.unwrap();
    tx.fetch_i64(
        "SELECT id FROM trade WHERE id = $1 FOR UPDATE",
        &[Param::I64(id)],
    )
    .await
    .unwrap();
    (pg, tx)
}

/// `(state, version)` of an allocation row.
async fn alloc(db: &TestDb, id: i64) -> (String, i32) {
    sqlx::query_as("SELECT state, version FROM allocation WHERE id = $1")
        .bind(id)
        .fetch_one(&db.pool)
        .await
        .unwrap()
}

fn peti(n: i64) -> Qty {
    Qty::from_e4(n * PETI)
}

/// (a) No allocations: the qty goes down, version + 1, nothing reversed.
#[tokio::test]
async fn pg_cut_store_no_allocations_lowers_qty() {
    let Some(db) = test_db("cut_none").await else {
        return;
    };
    let id = db.seed_trade(Seed::unfixed()).await;
    let (pg, mut tx) = locked_tx(&db, id).await;
    let out = cut_qty(
        &PgCutStore::new(db.pool.clone()),
        &mut tx,
        TradeId::new(id),
        peti(1),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(out.qty, peti(1));
    assert_eq!(out.version, Version::new(2));
    assert!(out.reversed.is_empty());
    assert_eq!(db.qty_version(id).await, (PETI, Some(2), 2));
    drop(pg);
    db.drop().await;
}

/// (b) Three unreleased rows: a 2-peti cut reverses the two newest, highest id first; the rows
/// are locked until COMMIT.
#[tokio::test]
async fn pg_cut_store_partial_reversal_newest_first() {
    let Some(db) = test_db("cut_partial").await else {
        return;
    };
    let id = db
        .seed_trade(Seed {
            qty: 3 * PETI,
            qty_packages: Some(3),
            ..Seed::unfixed()
        })
        .await;
    let a1 = db.seed_allocation(id, "PREVIEW", 1, PETI).await;
    let a2 = db.seed_allocation(id, "COMMITTED", 2, PETI).await;
    let a3 = db.seed_allocation(id, "BILLED", 3, PETI).await;
    let (pg, mut tx) = locked_tx(&db, id).await;
    let out = cut_qty(
        &PgCutStore::new(db.pool.clone()),
        &mut tx,
        TradeId::new(id),
        peti(2),
    )
    .await
    .unwrap();
    assert_eq!(
        out.reversed,
        vec![AllocationId::new(a3), AllocationId::new(a2)]
    );
    // The allocation rows are held by the cut's txn.
    let err = sqlx::query("SELECT id FROM allocation WHERE trade_id = $1 FOR UPDATE NOWAIT")
        .bind(id)
        .fetch_all(&db.pool)
        .await
        .unwrap_err();
    let code = err.as_database_error().and_then(|e| e.code()).unwrap();
    assert_eq!(code, "55P03", "allocation rows are not locked");
    tx.commit().await.unwrap();
    assert_eq!(out.qty, peti(1));
    assert_eq!(out.version, Version::new(2));
    assert_eq!(db.qty_version(id).await, (PETI, Some(3), 2));
    assert_eq!(alloc(&db, a1).await, ("PREVIEW".to_owned(), 1));
    assert_eq!(alloc(&db, a2).await, ("REVERSED".to_owned(), 2));
    assert_eq!(alloc(&db, a3).await, ("REVERSED".to_owned(), 2));
    drop(pg);
    db.drop().await;
}

/// (c) A cut below the delivered qty (one RELEASED peti) is 2005 `RELEASED_LOCKED`; nothing changes.
#[tokio::test]
async fn pg_cut_store_below_delivered_is_released_locked() {
    let Some(db) = test_db("cut_released").await else {
        return;
    };
    let id = db.seed_trade(Seed::unfixed()).await;
    let a1 = db.seed_allocation(id, "RELEASED", 1, PETI).await;
    let a2 = db.seed_allocation(id, "COMMITTED", 2, PETI).await;
    let before = db.row_json(id).await;
    let (pg, mut tx) = locked_tx(&db, id).await;
    let err = cut_qty(
        &PgCutStore::new(db.pool.clone()),
        &mut tx,
        TradeId::new(id),
        peti(2),
    )
    .await
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::ReleasedLocked);
    assert_eq!(err.code.num(), 2005);
    tx.commit().await.unwrap();
    assert_eq!(db.row_json(id).await, before);
    assert_eq!(alloc(&db, a1).await, ("RELEASED".to_owned(), 1));
    assert_eq!(alloc(&db, a2).await, ("COMMITTED".to_owned(), 1));
    drop(pg);
    db.drop().await;
}

/// (d) `set_trade_qty` at a stale expected version is `VERSION_STALE` and writes nothing.
#[tokio::test]
async fn pg_cut_store_stale_version_is_version_stale() {
    let Some(db) = test_db("cut_stale").await else {
        return;
    };
    let id = db.seed_trade(Seed::unfixed()).await;
    let (pg, mut tx) = locked_tx(&db, id).await;
    let err = PgCutStore::new(db.pool.clone())
        .set_trade_qty(&mut tx, TradeId::new(id), Version::new(9), peti(1))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::VersionStale);
    tx.commit().await.unwrap();
    assert_eq!(db.qty_version(id).await, (2 * PETI, Some(2), 1));
    drop(pg);
    db.drop().await;
}

/// (e) A missing trade is `NOT_FOUND`, from the cut and from `set_trade_qty`.
#[tokio::test]
async fn pg_cut_store_missing_trade_is_not_found() {
    let Some(db) = test_db("cut_missing").await else {
        return;
    };
    let store = PgCutStore::new(db.pool.clone());
    let (pg, mut tx) = locked_tx(&db, 999).await;
    let err = cut_qty(&store, &mut tx, TradeId::new(999), peti(1))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
    let err = store
        .set_trade_qty(&mut tx, TradeId::new(999), Version::new(1), peti(1))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
    drop(tx);
    drop(pg);
    db.drop().await;
}
