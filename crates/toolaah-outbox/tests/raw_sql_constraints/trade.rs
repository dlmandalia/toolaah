//! trade attacks: T4 on INSERT (R6, R7) and UPDATE OF `booking_post_id` (R20), and the
//! `trade.booking_post_id` unique constraint (R8).

use crate::{DAY, bp, exec, expect_err, run, seed_party, trade_sql};

#[tokio::test]
async fn r06_trade_parent_sending() {
    run("r06", |db| async move {
        let mut su = db.su().await;
        seed_party(&mut su).await;
        let id = bp(&mut su, "k1", "01", "SENDING", 0).await;
        let res = exec(&mut db.app().await, &trade_sql(1, DAY, "01", Some(id))).await;
        expect_err(res, "P0001", "toolaah:bp_posted");
    })
    .await;
}

#[tokio::test]
async fn r07_trade_other_trade_day() {
    run("r07", |db| async move {
        let mut su = db.su().await;
        seed_party(&mut su).await;
        let id = bp(&mut su, "k1", "01", "POSTED", 0).await;
        let res = exec(
            &mut db.app().await,
            &trade_sql(1, "2026-12-04", "01", Some(id)),
        )
        .await;
        expect_err(res, "P0001", "toolaah:bp_posted");
    })
    .await;
}

/// The second trade has its own `dup_key`, so only `trade.booking_post_id` UNIQUE can reject.
#[tokio::test]
async fn r08_second_trade_same_booking_post() {
    run("r08", |db| async move {
        let mut su = db.su().await;
        seed_party(&mut su).await;
        let id = bp(&mut su, "k1", "01", "POSTED", 0).await;
        exec(&mut su, &trade_sql(1, DAY, "01", Some(id)))
            .await
            .unwrap();
        let res = exec(&mut db.app().await, &trade_sql(2, DAY, "02", Some(id))).await;
        expect_err(res, "23505", "trade_booking_post_id_key");
    })
    .await;
}

#[tokio::test]
async fn r20_update_trade_booking_post_id() {
    run("r20", |db| async move {
        let mut su = db.su().await;
        seed_party(&mut su).await;
        let id = bp(&mut su, "k1", "01", "POSTED", 0).await;
        let other = bp(&mut su, "k2", "02", "POSTED", 0).await;
        exec(&mut su, &trade_sql(1, DAY, "01", Some(id)))
            .await
            .unwrap();
        let res = exec(
            &mut db.app().await,
            &format!("update trade set booking_post_id = {other} where booking_post_id = {id}"),
        )
        .await;
        expect_err(res, "P0001", "toolaah:bp_posted");
    })
    .await;
}
