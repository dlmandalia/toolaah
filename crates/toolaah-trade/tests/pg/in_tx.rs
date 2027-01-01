//! CR-157: `create_in_tx` in a real `PgDb` txn with the real `PgLedger`. Each case runs on a fresh
//! schema and prints `SKIP` without `TOOLAAH_TEST_DB_URL`. The `PgDb` is single_node
//! (`standbys_needed = 0`), as in the PC-only product, so a standalone PG16 serves.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use sqlx::Row;
use toolaah_db::db::{DbConfig, PgDb};
use toolaah_ledger::pg::PgLedger;
use toolaah_ports::{
    Clock, Db, ErrorCode, IstDate, Ledger, Mono, Param, PricingType, Source, TradeCreate, Tx,
    UtcTime, WriteCtx,
};
use toolaah_trade::create::{TradeCreator, TxCreated, create_in_tx};
use toolaah_trade::pg::PgTrade;
use toolaah_types::Money;

use super::db::{FixedClock, START, TestDb, TestLedger, body, ctx, handle, idem, test_db};

const PROBE_SQL: &str = "INSERT INTO cr157_probe (id) VALUES ($1)";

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

/// The test schema plus the probe table, a `PgDb` on it and the real ledger.
async fn setup(name: &str) -> Option<(TestDb, PgDb, PgLedger)> {
    let db = test_db(name).await?;
    sqlx::query("CREATE TABLE cr157_probe (id bigint PRIMARY KEY)")
        .execute(&db.pool)
        .await
        .unwrap();
    let mut cfg = DbConfig::new(db.scoped_url());
    cfg.standbys_needed = 0;
    let pg = PgDb::new(cfg, Arc::new(WaitClock)).unwrap();
    let ledger = PgLedger::new(db.pool.clone());
    Some((db, pg, ledger))
}

/// `create_in_tx` on `tx` with the test dup key and clock.
async fn create(tx: &mut Box<dyn Tx>, c: &WriteCtx, b: TradeCreate) -> TxCreated {
    create_in_tx(&mut **tx, c, b, &*idem(), &FixedClock)
        .await
        .unwrap()
}

async fn count(db: &TestDb, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(&db.pool).await.unwrap()
}

async fn serial(db: &TestDb, id: i64) -> i32 {
    sqlx::query_scalar("SELECT serial FROM trade WHERE id = $1")
        .bind(id)
        .fetch_one(&db.pool)
        .await
        .unwrap()
}

/// The stored row without the columns two creates never share.
async fn row_core(db: &TestDb, id: i64) -> String {
    sqlx::query_scalar(
        "SELECT (to_jsonb(t) - 'id' - 'ref' - 'serial' - 'created_at' - 'updated_at')::text \
         FROM trade t WHERE id = $1",
    )
    .bind(id)
    .fetch_one(&db.pool)
    .await
    .unwrap()
}

/// (a) Dropped without commit: no trade, probe or event row, the head is unchanged and the next
/// create in the group still gets serial 1.
#[tokio::test]
async fn pg_create_in_tx_rollback_by_drop_leaves_nothing() {
    let Some((db, pg, ledger)) = setup("in_tx_rollback").await else {
        return;
    };
    let head = db.last_seq().await;
    let mut tx = pg.tx().await.unwrap();
    let created = create(&mut tx, &ctx(Source::Wa), body(1)).await;
    tx.execute(PROBE_SQL, &[Param::I64(1)]).await.unwrap();
    ledger.append(&mut tx, created.event).await.unwrap();
    drop(tx);

    assert_eq!(db.trade_count().await, 0);
    assert_eq!(count(&db, "SELECT count(*) FROM cr157_probe").await, 0);
    assert_eq!(count(&db, "SELECT count(*) FROM event").await, 0);
    assert_eq!(db.last_seq().await, head);

    let mut tx = pg.tx().await.unwrap();
    let next = create(&mut tx, &ctx(Source::Wa), body(1)).await;
    ledger.append(&mut tx, next.event).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(serial(&db, next.trade.id.get()).await, 1);
    drop(pg);
    db.drop().await;
}

/// (b) Committed: trade, probe and event rows exist, `after` is the row image and the chain verifies.
#[tokio::test]
async fn pg_create_in_tx_commit_writes_trade_event_probe() {
    let Some((db, pg, ledger)) = setup("in_tx_commit").await else {
        return;
    };
    let mut tx = pg.tx().await.unwrap();
    let created = create(&mut tx, &ctx(Source::Wa), body(1)).await;
    tx.execute(PROBE_SQL, &[Param::I64(1)]).await.unwrap();
    let seq = ledger.append(&mut tx, created.event.clone()).await.unwrap();
    tx.commit().await.unwrap();

    let id = created.trade.id.get();
    assert_eq!(db.trade_count().await, 1);
    assert_eq!(count(&db, "SELECT count(*) FROM cr157_probe").await, 1);
    assert_eq!(serial(&db, id).await, 1);
    let stored_ref: String = sqlx::query_scalar("SELECT ref FROM trade WHERE id = $1")
        .bind(id)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(stored_ref, created.trade.r#ref);
    assert_eq!(created.trade.r#ref, format!("T-{id:04}"));

    let ev = sqlx::query(
        "SELECT action, object_type, object_id, after::text AS after FROM event WHERE seq = $1",
    )
    .bind(seq.get())
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!(ev.get::<String, _>("action"), "trade.create");
    assert_eq!(ev.get::<String, _>("object_type"), "trade");
    assert_eq!(ev.get::<String, _>("object_id"), id.to_string());
    let image: String = sqlx::query_scalar("SELECT to_jsonb(t)::text FROM trade t WHERE id = $1")
        .bind(id)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(ev.get::<String, _>("after"), image);
    assert_eq!(created.event.after.as_deref(), Some(image.as_str()));
    assert_eq!(ledger.verify_chain().await.unwrap(), seq);
    drop(pg);
    db.drop().await;
}

/// (c) A held dup key is `DUPLICATE_HELD`, as on the REST path; the `Tx` still writes and commits.
#[tokio::test]
async fn pg_create_in_tx_duplicate_is_duplicate_held_and_tx_usable() {
    let Some((db, pg, ledger)) = setup("in_tx_dup").await else {
        return;
    };
    let mut tx = pg.tx().await.unwrap();
    let first = create(&mut tx, &ctx(Source::Wa), body(1)).await;
    ledger.append(&mut tx, first.event).await.unwrap();
    tx.commit().await.unwrap();

    let mut tx = pg.tx().await.unwrap();
    let err = create_in_tx(&mut *tx, &ctx(Source::Wa), body(1), &*idem(), &FixedClock)
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::DuplicateHeld);
    tx.execute(PROBE_SQL, &[Param::I64(2)]).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(count(&db, "SELECT count(*) FROM cr157_probe").await, 1);

    let rest = TradeCreator::new(
        handle(&db, Arc::new(TestLedger::default())).create_store(&ctx(Source::Wa)),
    )
    .create(&ctx(Source::Wa), body(1))
    .await
    .unwrap_err();
    assert_eq!(rest.code, err.code);
    assert_eq!(db.trade_count().await, 1);
    drop(pg);
    db.drop().await;
}

/// Every nullable rate field and `promised_date` set, `FIXED_MCX`.
fn full_body() -> TradeCreate {
    let mut b = body(2);
    b.pricing_type = PricingType::FixedMcx;
    b.mcx_paise = Some(Money::from_paise(7_500_000));
    b.gst_incl_price_paise = Some(Money::from_paise(7_800_000));
    b.spot_usd_oz_e4 = Some(26_500_000);
    b.spot_prem_usd_oz_e4 = Some(20_000);
    b.fx_usd_inr_e4 = Some(840_000);
    b.duty_inr_per_unit_paise = Some(Money::from_paise(60_000));
    b.promised_date = Some(IstDate {
        year: 2027,
        month: 2,
        day: 3,
    });
    b
}

/// Every nullable field None (an INCOMPLETE `FIXED_MCX`) and no message id.
fn bare_body() -> TradeCreate {
    let mut b = body(2);
    b.pricing_type = PricingType::FixedMcx;
    b.premium_paise = None;
    b
}

/// (d) `Source::Ui`: the REST create and `create_in_tx` store the same row.
#[tokio::test]
async fn pg_create_in_tx_same_row_as_rest() {
    let Some((db, pg, ledger)) = setup("in_tx_same").await else {
        return;
    };
    let ledger = Arc::new(ledger);
    let h = PgTrade::new(
        db.pool.clone(),
        ledger.clone(),
        idem(),
        Arc::new(FixedClock),
    );
    let mut bare_ctx = ctx(Source::Ui);
    bare_ctx.msg_id = None;
    for (c, b) in [(ctx(Source::Ui), full_body()), (bare_ctx, bare_body())] {
        let rest = TradeCreator::new(h.create_store(&c))
            .create(&c, b.clone())
            .await
            .unwrap();
        let mut tx = pg.tx().await.unwrap();
        let created = create(&mut tx, &c, b).await;
        ledger.append(&mut tx, created.event).await.unwrap();
        tx.commit().await.unwrap();

        let want = row_core(&db, rest.id.get()).await;
        assert_eq!(row_core(&db, created.trade.id.get()).await, want);
        let mut trade = created.trade;
        trade.id = rest.id;
        trade.r#ref = rest.r#ref.clone();
        assert_eq!(trade, rest);
    }
    assert!(
        row_core(&db, 1)
            .await
            .contains("\"promised_date\": \"2027-02-03\"")
    );
    assert!(row_core(&db, 3).await.contains("\"src_msg_id\": null"));
    ledger.verify_chain().await.unwrap();
    drop(pg);
    db.drop().await;
}

/// CR-159: committed `create_in_tx` with `qty_packages` `pkgs`; the stored column, the event
/// `after` and `created.event.after` all carry `want` (the JSON value) and the after-image is the
/// row image.
async fn qty_packages_case(name: &str, pkgs: Option<u32>, want: &str) {
    let Some((db, pg, ledger)) = setup(name).await else {
        return;
    };
    let mut b = body(1);
    b.qty_packages = pkgs;
    let mut tx = pg.tx().await.unwrap();
    let created = create(&mut tx, &ctx(Source::Wa), b).await;
    let seq = ledger.append(&mut tx, created.event.clone()).await.unwrap();
    tx.commit().await.unwrap();

    let id = created.trade.id.get();
    let stored: Option<i64> = sqlx::query_scalar("SELECT qty_packages FROM trade WHERE id = $1")
        .bind(id)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(stored, pkgs.map(i64::from));
    let after: String = sqlx::query_scalar("SELECT after::text FROM event WHERE seq = $1")
        .bind(seq.get())
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert!(
        after.contains(&format!("\"qty_packages\": {want}")),
        "{after}"
    );
    let image: String = sqlx::query_scalar("SELECT to_jsonb(t)::text FROM trade t WHERE id = $1")
        .bind(id)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(after, image);
    assert_eq!(created.event.after.as_deref(), Some(image.as_str()));
    drop(pg);
    db.drop().await;
}

/// (e) CR-159: `qty_packages = Some(2)` stores 2, and the event after-image shows 2.
#[tokio::test]
async fn pg_create_in_tx_qty_packages_some_is_stored() {
    qty_packages_case("in_tx_pkgs_some", Some(2), "2").await;
}

/// (f) CR-159: `qty_packages = None` stores NULL, and the event after-image shows null.
#[tokio::test]
async fn pg_create_in_tx_qty_packages_none_is_null() {
    qty_packages_case("in_tx_pkgs_none", None, "null").await;
}
