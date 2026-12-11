//! AC 5: two handovers on two DOs over the same two trades, allocations listed in opposite trade
//! order, run concurrently through two `PgDelivery` handles: both commit, no 40P01 or `BUSY`, and
//! the credits stay inside the net (`trg_dnc_cap`, `trg_dn_sums` at COMMIT).

use super::support::{
    HANDOVER, PETI, aids, alloc, claim, claim_state, counts, ctx, masters, peti, seed_live_net,
    test_db, trade,
};

#[tokio::test]
async fn pg_delivery_net_on_two_deliveries_opposite_trade_order() {
    let Some(t) = test_db("on_order").await else {
        return;
    };
    let m = masters(&t.pool).await;
    let t1 = trade(&t.pool, &m, PETI, 1).await;
    let t2 = trade(&t.pool, &m, PETI, 2).await;
    for tr in [t1, t2] {
        alloc(
            &t.pool,
            &m,
            tr,
            PETI - 2_000,
            true,
            "RELEASED",
            Some(m.do_old),
        )
        .await;
    }
    let net = seed_live_net(
        &t.pool,
        &m,
        m.do_old,
        &[(t1, -2_000), (t2, -2_000)],
        "AWAIT_PICK",
    )
    .await;
    let a1 = peti(&t.pool, &m, t1, 1_000, m.do_new).await;
    let a2 = peti(&t.pool, &m, t2, 1_000, m.do_new).await;
    let b1 = peti(&t.pool, &m, t1, 1_000, m.do_other).await;
    let b2 = peti(&t.pool, &m, t2, 1_000, m.do_other).await;
    claim(&t.pool, "wamid.order.a").await;
    claim(&t.pool, "wamid.order.b").await;
    let first = t.service(true, m.issuer);
    let second = t.service(true, m.issuer);
    let ctx_a = ctx(Some("wamid.order.a"));
    let ctx_b = ctx(Some("wamid.order.b"));

    let (ra, rb) = tokio::join!(
        first.handover(&ctx_a, aids(&[a1, a2]), HANDOVER),
        second.handover(&ctx_b, aids(&[b2, b1]), HANDOVER),
    );
    ra.unwrap();
    rb.unwrap();

    let credits: Vec<(i64, i64, i64)> = sqlx::query_as(
        "SELECT trade_id, receipt_id, credit_e4 FROM delivery_net_credit WHERE net_id = $1 ORDER BY receipt_id, trade_id",
    )
    .bind(net)
    .fetch_all(&t.pool)
    .await
    .unwrap();
    assert_eq!(
        credits,
        vec![
            (t1, m.do_new, 1_000),
            (t2, m.do_new, 1_000),
            (t1, m.do_other, 1_000),
            (t2, m.do_other, 1_000),
        ]
    );
    let status: String = sqlx::query_scalar("SELECT status FROM delivery_net WHERE id = $1")
        .bind(net)
        .fetch_one(&t.pool)
        .await
        .unwrap();
    assert_eq!(status, "FULFILLED");
    let c = counts(&t.pool).await;
    assert_eq!((c.released, c.nets, c.credits), (6, 1, 4));
    for key in ["wamid.order.a", "wamid.order.b"] {
        assert_eq!(claim_state(&t.pool, key).await.as_deref(), Some("DONE"));
    }
    t.drop_schema().await;
}
