//! `PgHandoverStore::lock`: rows, missing ids, the allocation row lock and the trade share lock.

use std::sync::Arc;

use toolaah_delivery::handover::{AllocState, HandoverRow, HandoverStore};
use toolaah_ports::IstDate;
use toolaah_types::{TradeId, Version};

use crate::support::{BLOCKED, FINISH, aid, alloc, masters, store, test_db, trade};

const DO: IstDate = IstDate {
    year: 2027,
    month: 1,
    day: 10,
};

/// a. Two allocations on one trade come back ascending with state, date, version and trade id.
#[tokio::test]
async fn lock_returns_rows_ascending() {
    let Some(t) = test_db("lock_rows").await else {
        return;
    };
    let m = masters(&t.pool).await;
    let tr = trade(&t.pool, m, 1).await;
    let a1 = alloc(&t.pool, m, tr, "COMMITTED").await;
    let a2 = alloc(&t.pool, m, tr, "BILLED").await;
    let (store, ledger) = store();

    let mut tx = t.tx().await;
    let rows = store.lock(&mut tx, &[aid(a1), aid(a2)]).await.unwrap();
    drop(tx);

    assert_eq!(
        rows,
        vec![
            HandoverRow {
                id: aid(a1),
                trade_id: TradeId::new(tr),
                state: AllocState::Committed,
                delivery_date: DO,
                version: Version::INITIAL,
            },
            HandoverRow {
                id: aid(a2),
                trade_id: TradeId::new(tr),
                state: AllocState::Billed,
                delivery_date: DO,
                version: Version::INITIAL,
            },
        ]
    );
    assert_eq!(ledger.calls(), 0);
    t.drop_schema().await;
}

/// b. Unknown ids give no rows; a mix gives only the known rows.
#[tokio::test]
async fn lock_leaves_out_missing_ids() {
    let Some(t) = test_db("lock_missing").await else {
        return;
    };
    let m = masters(&t.pool).await;
    let tr = trade(&t.pool, m, 1).await;
    let a1 = alloc(&t.pool, m, tr, "COMMITTED").await;
    let (store, _ledger) = store();

    let mut tx = t.tx().await;
    let none = store.lock(&mut tx, &[aid(a1 + 100), aid(a1 + 101)]).await;
    assert_eq!(none.unwrap(), vec![]);

    let mixed = store
        .lock(&mut tx, &[aid(a1), aid(a1 + 100)])
        .await
        .unwrap();
    assert_eq!(mixed.len(), 1);
    assert_eq!(mixed.first().map(|r| r.id), Some(aid(a1)));
    drop(tx);
    t.drop_schema().await;
}

/// c. While A holds `lock` on an allocation, B's `lock` on it waits; after A rolls back, B finishes.
#[tokio::test]
async fn lock_blocks_on_held_allocation() {
    let Some(t) = test_db("lock_conflict").await else {
        return;
    };
    let m = masters(&t.pool).await;
    let tr = trade(&t.pool, m, 1).await;
    let a1 = alloc(&t.pool, m, tr, "COMMITTED").await;
    let (store, _ledger) = store();
    let store = Arc::new(store);

    let mut a = t.tx().await;
    store.lock(&mut a, &[aid(a1)]).await.unwrap();

    let db = t.db();
    let s = store.clone();
    let mut b = tokio::spawn(async move {
        let mut tx = db.tx().await?;
        s.lock(&mut tx, &[aid(a1)]).await
    });
    assert!(
        tokio::time::timeout(BLOCKED, &mut b).await.is_err(),
        "B locked a row A holds FOR UPDATE"
    );

    drop(a);
    let rows = tokio::time::timeout(FINISH, b)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(rows.len(), 1);
    t.drop_schema().await;
}

/// d. While another txn holds `trade FOR UPDATE`, `lock` on that trade's allocation waits.
#[tokio::test]
async fn lock_takes_trade_share_first() {
    let Some(t) = test_db("lock_trade_share").await else {
        return;
    };
    let m = masters(&t.pool).await;
    let tr = trade(&t.pool, m, 1).await;
    let a1 = alloc(&t.pool, m, tr, "COMMITTED").await;
    let (store, _ledger) = store();
    let store = Arc::new(store);

    let mut holder = t.pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM trade WHERE id = $1 FOR UPDATE")
        .bind(tr)
        .execute(&mut *holder)
        .await
        .unwrap();

    let db = t.db();
    let s = store.clone();
    let mut b = tokio::spawn(async move {
        let mut tx = db.tx().await?;
        s.lock(&mut tx, &[aid(a1)]).await
    });
    assert!(
        tokio::time::timeout(BLOCKED, &mut b).await.is_err(),
        "lock did not wait for trade FOR SHARE"
    );

    holder.rollback().await.unwrap();
    let rows = tokio::time::timeout(FINISH, b)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(rows.len(), 1);
    t.drop_schema().await;
}
