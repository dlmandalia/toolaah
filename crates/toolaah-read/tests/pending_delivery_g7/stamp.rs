//! R14 (CR-034): the settle stamp is written in its own transaction or not at all, a second
//! stamp is a no-op, and `trg_trade_closed_short_immut` rejects a rewrite or a clear with
//! `P0001`, all as `toolaah_app`. The FR-159 settle path is in `toolaah-delivery`, which this
//! crate cannot call, so the stamp statement and the trigger are driven directly
//! (evidence/U3.31/defects.md).

use sqlx::{Connection, PgConnection};

use crate::fixture::{KG, Short, seed, short_trade, stamp};
use crate::harness::TestDb;

/// The fixture without a stamp, the unstamped 7 / 6.8 short trade and a `toolaah_app` session.
async fn unstamped(db: &TestDb) -> (i64, PgConnection) {
    let admin = db.admin_pool().await;
    let mut app = db.app_conn().await;
    let fx = seed(&admin, &mut app, Short::Without).await;
    let mut c = admin.acquire().await.unwrap();
    let id = short_trade(&admin, &mut c, fx.a, fx.silver).await;
    (id, app)
}

/// `closed_short_at` as text (or None) and `short_closed_qty`.
async fn stamp_of(c: &mut PgConnection, id: i64) -> (Option<String>, i64) {
    sqlx::query_as("SELECT closed_short_at::text, short_closed_qty FROM trade WHERE id = $1")
        .bind(id)
        .fetch_one(c)
        .await
        .unwrap()
}

pub async fn r14_stamp_same_txn_rollback() {
    let db = TestDb::new().await;
    let (id, mut app) = unstamped(&db).await;
    let short = 2 * KG / 10;

    let mut tx = app.begin().await.unwrap();
    assert_eq!(stamp(&mut tx, id, short).await, 1);
    let inside = stamp_of(&mut tx, id).await;
    assert!(inside.0.is_some() && inside.1 == short, "{inside:?}");
    tx.rollback().await.unwrap();
    assert_eq!(
        stamp_of(&mut app, id).await,
        (None, 0),
        "rolled back with its transaction"
    );

    let mut tx = app.begin().await.unwrap();
    assert_eq!(stamp(&mut tx, id, short).await, 1);
    tx.commit().await.unwrap();
    let (at, qty) = stamp_of(&mut app, id).await;
    assert!(at.is_some());
    assert_eq!(qty, short);
}

pub async fn r14_second_stamp_is_noop() {
    let db = TestDb::new().await;
    let (id, mut app) = unstamped(&db).await;
    assert_eq!(stamp(&mut app, id, 2 * KG / 10).await, 1);
    let first = stamp_of(&mut app, id).await;
    assert_eq!(
        stamp(&mut app, id, 3 * KG / 10).await,
        0,
        "WHERE closed_short_at IS NULL"
    );
    assert_eq!(stamp_of(&mut app, id).await, first, "value unchanged");
}

pub async fn r14_trigger_rejects_rewrite_and_clear() {
    let db = TestDb::new().await;
    let (id, mut app) = unstamped(&db).await;
    assert_eq!(stamp(&mut app, id, 2 * KG / 10).await, 1);
    let first = stamp_of(&mut app, id).await;
    for update in [
        "UPDATE trade SET closed_short_at = closed_short_at + interval '1 second' WHERE id = $1",
        "UPDATE trade SET closed_short_at = NULL, short_closed_qty = 0 WHERE id = $1",
        "UPDATE trade SET closed_short_at = NULL WHERE id = $1",
        "UPDATE trade SET short_closed_qty = short_closed_qty + 1 WHERE id = $1",
    ] {
        let err = sqlx::query(update)
            .bind(id)
            .execute(&mut app)
            .await
            .expect_err(update);
        let db_err = err
            .as_database_error()
            .unwrap_or_else(|| panic!("{update}: {err}"));
        assert_eq!(db_err.code().as_deref(), Some("P0001"), "{update}: {err}");
        assert!(
            db_err.message().contains("trg_trade_closed_short_immut"),
            "{update}: {err}"
        );
    }
    assert_eq!(stamp_of(&mut app, id).await, first, "value unchanged");
}
