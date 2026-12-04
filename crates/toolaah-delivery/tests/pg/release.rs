//! `PgHandoverStore::release`: the update, the one ledger event, a stale version, no rows and a
//! closed-short trade.

use toolaah_delivery::handover::{HandoverStore, Release};
use toolaah_ports::{ErrorCode, Source, UtcTime};
use toolaah_types::Version;

use crate::support::{
    DO_DATE, HANDOVER, NOW, aid, alloc, ctx, masters, row, store, test_db, trade,
};

fn release(id: i64, version: i32) -> Release {
    Release {
        id: aid(id),
        delivery_date: HANDOVER,
        expected_version: Version::new(version),
    }
}

/// e. Rows become `RELEASED` on the handover date at `version + 1`; one ledger event, last.
#[tokio::test]
async fn release_updates_rows_and_appends_once() {
    let Some(t) = test_db("release_ok").await else {
        return;
    };
    let m = masters(&t.pool).await;
    let tr = trade(&t.pool, m, 1).await;
    let a1 = alloc(&t.pool, m, tr, "COMMITTED").await;
    let a2 = alloc(&t.pool, m, tr, "BILLED").await;
    let (store, ledger) = store();

    let mut tx = t.tx().await;
    let rows = store.lock(&mut tx, &[aid(a1), aid(a2)]).await.unwrap();
    let releases: Vec<Release> = rows
        .iter()
        .map(|r| release(r.id.get(), r.version.get()))
        .collect();
    store.release(&mut tx, &ctx(), &releases).await.unwrap();
    tx.commit().await.unwrap();

    for id in [a1, a2] {
        assert_eq!(
            row(&t.pool, id).await,
            ("RELEASED".to_owned(), "2027-01-15".to_owned(), 2)
        );
    }
    assert_eq!(ledger.calls(), 1);
    let ev = ledger.last().unwrap();
    assert_eq!(ev.action, "allocation.handover");
    assert_eq!(ev.object_type, "allocation");
    assert_eq!(ev.object_id, format!("{a1},{a2}"));
    assert_eq!(ev.version, Version::INITIAL);
    assert_eq!(ev.at, UtcTime::from_unix_micros(NOW));
    assert_eq!(ev.actor, "919800000001");
    assert_eq!(ev.source, Source::Wa);
    assert_eq!(ev.msg_id.as_deref(), Some("wamid.u2-00i"));
    assert_eq!(
        ev.after.as_deref(),
        Some(
            format!(
                r#"{{"delivery_date":"2027-01-15","allocations":[{{"id":{a1},"version":2}},{{"id":{a2},"version":2}}]}}"#
            )
            .as_str()
        )
    );
    t.drop_schema().await;
}

/// f. A wrong expected version is `VERSION_STALE`, no ledger call, and nothing changes after rollback.
#[tokio::test]
async fn release_stale_version_writes_nothing() {
    let Some(t) = test_db("release_stale").await else {
        return;
    };
    let m = masters(&t.pool).await;
    let tr = trade(&t.pool, m, 1).await;
    let a1 = alloc(&t.pool, m, tr, "COMMITTED").await;
    let a2 = alloc(&t.pool, m, tr, "COMMITTED").await;
    let (store, ledger) = store();

    let mut tx = t.tx().await;
    store.lock(&mut tx, &[aid(a1), aid(a2)]).await.unwrap();
    let err = store
        .release(&mut tx, &ctx(), &[release(a1, 1), release(a2, 7)])
        .await
        .unwrap_err();
    drop(tx);

    assert_eq!(err.code, ErrorCode::VersionStale);
    assert_eq!(ledger.calls(), 0);
    for id in [a1, a2] {
        assert_eq!(
            row(&t.pool, id).await,
            ("COMMITTED".to_owned(), DO_DATE.to_owned(), 1)
        );
    }
    t.drop_schema().await;
}

/// g. No rows: `Ok(())`, no write, no ledger call.
#[tokio::test]
async fn release_empty_writes_nothing() {
    let Some(t) = test_db("release_empty").await else {
        return;
    };
    let m = masters(&t.pool).await;
    let tr = trade(&t.pool, m, 1).await;
    let a1 = alloc(&t.pool, m, tr, "COMMITTED").await;
    let (store, ledger) = store();

    let mut tx = t.tx().await;
    store.release(&mut tx, &ctx(), &[]).await.unwrap();
    tx.commit().await.unwrap();

    assert_eq!(ledger.calls(), 0);
    assert_eq!(
        row(&t.pool, a1).await,
        ("COMMITTED".to_owned(), DO_DATE.to_owned(), 1)
    );
    t.drop_schema().await;
}

/// h. On a closed-short trade the 0209 trigger (P0001) refuses the update; today it maps to `INTERNAL`.
#[tokio::test]
async fn release_on_closed_short_trade_is_internal() {
    let Some(t) = test_db("release_closed_short").await else {
        return;
    };
    let m = masters(&t.pool).await;
    let tr = trade(&t.pool, m, 1).await;
    let a1 = alloc(&t.pool, m, tr, "COMMITTED").await;
    sqlx::query("UPDATE trade SET closed_short_at = now(), short_closed_qty = 10000 WHERE id = $1")
        .bind(tr)
        .execute(&t.pool)
        .await
        .unwrap();
    let (store, ledger) = store();

    let mut tx = t.tx().await;
    let rows = store.lock(&mut tx, &[aid(a1)]).await.unwrap();
    assert_eq!(rows.len(), 1);
    let err = store
        .release(&mut tx, &ctx(), &[release(a1, 1)])
        .await
        .unwrap_err();
    drop(tx);

    assert_eq!(err.code, ErrorCode::Internal);
    assert!(err.detail.contains("2028 TRADE_CLOSED_SHORT"), "{err:?}");
    assert_eq!(ledger.calls(), 0);
    assert_eq!(
        row(&t.pool, a1).await,
        ("COMMITTED".to_owned(), DO_DATE.to_owned(), 1)
    );
    t.drop_schema().await;
}
