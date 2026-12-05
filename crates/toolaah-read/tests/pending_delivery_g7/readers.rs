//! R4: the `pending` / `status` readers of data.md §1 on a short-closed row, and the pre-0209
//! rule on every other row, read as `toolaah_app`.

use sqlx::PgConnection;

use crate::fixture::{Fixture, KG, Short, seed};
use crate::harness::TestDb;

async fn seeded(db: &TestDb) -> (Fixture, PgConnection) {
    let admin = db.admin_pool().await;
    let mut app = db.app_conn().await;
    let fx = seed(&admin, &mut app, Short::With).await;
    (fx, app)
}

pub async fn r4_short_closed_view_row() {
    let db = TestDb::new().await;
    let (fx, mut app) = seeded(&db).await;
    let short = fx.short.unwrap();
    let (qty, delivered, pending, status, closed_short, short_closed_qty): (
        i64,
        i64,
        i64,
        String,
        bool,
        i64,
    ) = sqlx::query_as(
        "SELECT t.qty, d.delivered_qty, d.pending, d.status, d.closed_short, d.short_closed_qty \
         FROM trade t JOIN trade_delivery_v d ON d.trade_id = t.id WHERE t.id = $1",
    )
    .bind(short)
    .fetch_one(&mut app)
    .await
    .unwrap();
    assert_eq!((qty, delivered), (7 * KG, 68 * KG / 10));
    assert_eq!(pending, 0);
    assert_eq!(status, "DELIVERED");
    assert!(closed_short);
    assert_eq!(short_closed_qty, qty - delivered);
}

pub async fn r4_readers_exclude_short_closed() {
    let db = TestDb::new().await;
    let (fx, mut app) = seeded(&db).await;
    let short = fx.short.unwrap();

    // `GET /pending` / U1.65 `v_pending`: settled shorts leave the list.
    let listed: i64 = sqlx::query_scalar("SELECT count(*) FROM v_pending WHERE trade_id = $1")
        .bind(short)
        .fetch_one(&mut app)
        .await
        .unwrap();
    assert_eq!(listed, 0, "v_pending");
    let still: i64 = sqlx::query_scalar("SELECT count(*) FROM v_pending WHERE trade_id = $1")
        .bind(fx.a_sell_dated)
        .fetch_one(&mut app)
        .await
        .unwrap();
    assert_eq!(still, 1, "a part-delivered trade stays in v_pending");

    // `v_trade_position`: the view pending, 0, not a recomputed qty - delivered.
    let (pending, status): (i64, String) =
        sqlx::query_as("SELECT pending, status FROM v_trade_position WHERE trade_id = $1")
            .bind(short)
            .fetch_one(&mut app)
            .await
            .unwrap();
    assert_eq!(
        (pending, status.as_str()),
        (0, "DELIVERED"),
        "v_trade_position"
    );

    // `v_dashboard_party_period` carries no pending of its own and never recomputes it.
    let columns: Vec<String> = sqlx::query_scalar(
        "SELECT column_name::text FROM information_schema.columns \
         WHERE table_name = 'v_dashboard_party_period' ORDER BY ordinal_position",
    )
    .fetch_all(&mut app)
    .await
    .unwrap();
    assert!(!columns.is_empty(), "v_dashboard_party_period visible");
    assert!(
        columns
            .iter()
            .all(|c| !c.contains("pending") && !c.contains("deliver")),
        "{columns:?}"
    );
    let def: String =
        sqlx::query_scalar("SELECT pg_get_viewdef('v_dashboard_party_period'::regclass)")
            .fetch_one(&mut app)
            .await
            .unwrap();
    assert!(
        !def.contains("delivered") && !def.contains("pending"),
        "{def}"
    );

    // M12 / U2.32 due-scan: `pending > 0` and OPEN / PART_DELIVERED.
    let due: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM trade_delivery_v \
         WHERE trade_id = $1 AND pending > 0 AND status IN ('OPEN', 'PART_DELIVERED')",
    )
    .bind(short)
    .fetch_one(&mut app)
    .await
    .unwrap();
    assert_eq!(due, 0, "due-scan");
}

pub async fn r4_non_short_rows_unchanged() {
    let db = TestDb::new().await;
    let (fx, mut app) = seeded(&db).await;
    let (rows, wrong): (i64, i64) = sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE d.pending <> t.qty - d.delivered_qty \
           OR d.status <> CASE \
             WHEN d.delivered_qty = 0 THEN 'OPEN' \
             WHEN t.qty - d.delivered_qty > 0 THEN 'PART_DELIVERED' \
             ELSE 'DELIVERED' END \
           OR d.closed_short OR d.short_closed_qty <> 0) \
         FROM trade t JOIN trade_delivery_v d ON d.trade_id = t.id WHERE t.id <> $1",
    )
    .bind(fx.short.unwrap())
    .fetch_one(&mut app)
    .await
    .unwrap();
    assert_eq!(rows, 7);
    assert_eq!(wrong, 0, "pre-0209 pending and status on non-short rows");
}
