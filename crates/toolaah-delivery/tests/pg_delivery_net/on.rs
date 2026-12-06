//! Flag on, the committing paths of txn §3 through `PgDelivery::handover`: a plain handover, credit
//! plus a new net, a multi-trade credit to FULFILLED, and the final-trade selection.

use super::support::{
    DO_DATE, HANDOVER, PETI, aids, alloc, claim, claim_state, counts, ctx, masters, peti, row,
    seed_live_net, test_db, trade,
};

const DONE: &str = "DONE";

/// AC 2: no `d_i <> 0` and no live net: the allocations are released with the seeded DO, no net,
/// one `allocation.handover` event, the claim row DONE.
#[tokio::test]
async fn pg_delivery_net_on_plain_handover() {
    let Some(t) = test_db("on_plain").await else {
        return;
    };
    let m = masters(&t.pool).await;
    let tr = trade(&t.pool, &m, 2 * PETI, 1).await;
    let a1 = peti(&t.pool, &m, tr, PETI, m.do_new).await;
    let a2 = peti(&t.pool, &m, tr, PETI, m.do_new).await;
    claim(&t.pool, "wamid.plain").await;

    t.service(true, m.issuer)
        .handover(&ctx(Some("wamid.plain")), aids(&[a2, a1]), HANDOVER)
        .await
        .unwrap();

    for id in [a1, a2] {
        assert_eq!(
            row(&t.pool, id).await,
            (
                "RELEASED".to_owned(),
                "2027-01-15".to_owned(),
                2,
                Some(m.do_new)
            )
        );
    }
    assert_eq!(counts(&t.pool).await.nets, 0);
    assert_eq!(t.ledger.actions(), vec!["allocation.handover"]);
    assert_eq!(
        claim_state(&t.pool, "wamid.plain").await.as_deref(),
        Some(DONE)
    );
    t.drop_schema().await;
}

/// AC 3: trade 1 is a member of a live AWAIT_PICK net of an older DO (credit-only) and trade 2 is
/// a final peti sell trade with `d_i <> 0`: one credit keyed by this DO, and one new net on (DO,
/// party, sell, commodity) with trade 2 as its member, in one commit.
#[tokio::test]
async fn pg_delivery_net_on_mixed_credit_and_new_net() {
    let Some(t) = test_db("on_mixed").await else {
        return;
    };
    let m = masters(&t.pool).await;
    let t1 = trade(&t.pool, &m, PETI, 1).await;
    alloc(
        &t.pool,
        &m,
        t1,
        PETI - 2_000,
        true,
        "RELEASED",
        Some(m.do_old),
    )
    .await;
    let old = seed_live_net(&t.pool, &m, m.do_old, &[(t1, -2_000)], "AWAIT_PICK").await;
    let a1 = peti(&t.pool, &m, t1, 2_000, m.do_new).await;
    let t2 = trade(&t.pool, &m, PETI, 2).await;
    let a2 = peti(&t.pool, &m, t2, PETI - 1_000, m.do_new).await;
    claim(&t.pool, "wamid.mixed").await;

    t.service(true, m.issuer)
        .handover(&ctx(Some("wamid.mixed")), aids(&[a1, a2]), HANDOVER)
        .await
        .unwrap();

    let credit: (i64, i64, i64, i64) =
        sqlx::query_as("SELECT net_id, trade_id, receipt_id, credit_e4 FROM delivery_net_credit")
            .fetch_one(&t.pool)
            .await
            .unwrap();
    assert_eq!(credit, (old, t1, m.do_new, 2_000));
    let net: (i64, i64, String) = sqlx::query_as(
        "SELECT id, net_e4, status FROM delivery_net WHERE do_id = $1 AND party_id = $2 AND side = 'sell' AND commodity_id = $3",
    )
    .bind(m.do_new)
    .bind(m.party)
    .bind(m.silver)
    .fetch_one(&t.pool)
    .await
    .unwrap();
    assert_eq!((net.1, net.2.as_str()), (-1_000, "AWAIT_PICK"));
    let members: Vec<i64> =
        sqlx::query_scalar("SELECT trade_id FROM delivery_net_trade WHERE net_id = $1")
            .bind(net.0)
            .fetch_all(&t.pool)
            .await
            .unwrap();
    assert_eq!(members, vec![t2]);
    for id in [a1, a2] {
        assert_eq!(row(&t.pool, id).await.0, "RELEASED");
    }
    assert_eq!(
        claim_state(&t.pool, "wamid.mixed").await.as_deref(),
        Some(DONE)
    );
    assert_eq!(t.ledger.actions(), vec!["allocation.handover"]);
    t.drop_schema().await;
}

/// AC 4: one live net (-0.3 kg) with two member trades, both delivered here: credits run per member
/// with `p_rem` (0.2 kg, then the 0.1 kg left), and the net becomes FULFILLED at `p_rem` 0.
#[tokio::test]
async fn pg_delivery_net_on_multi_trade_credit_to_fulfilled() {
    let Some(t) = test_db("on_multi").await else {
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
        &[(t1, -2_000), (t2, -1_000)],
        "AWAIT_PICK",
    )
    .await;
    let a1 = peti(&t.pool, &m, t1, 2_000, m.do_new).await;
    let a2 = peti(&t.pool, &m, t2, 2_000, m.do_new).await;
    claim(&t.pool, "wamid.multi").await;

    t.service(true, m.issuer)
        .handover(&ctx(Some("wamid.multi")), aids(&[a2, a1]), HANDOVER)
        .await
        .unwrap();

    let credits: Vec<(i64, i64, i64)> = sqlx::query_as(
        "SELECT trade_id, receipt_id, credit_e4 FROM delivery_net_credit WHERE net_id = $1 ORDER BY trade_id",
    )
    .bind(net)
    .fetch_all(&t.pool)
    .await
    .unwrap();
    assert_eq!(credits, vec![(t1, m.do_new, 2_000), (t2, m.do_new, 1_000)]);
    let status: String = sqlx::query_scalar("SELECT status FROM delivery_net WHERE id = $1")
        .bind(net)
        .fetch_one(&t.pool)
        .await
        .unwrap();
    assert_eq!(status, "FULFILLED");
    assert_eq!(counts(&t.pool).await.nets, 1, "credit-only: no new net");
    t.drop_schema().await;
}

/// AC 13: trade T has two booked allocations and only one is handed over, so T is not final: no
/// net, the allocation is still released. Handing over the other one makes T final, and its
/// `d_i <> 0` forms a net.
#[tokio::test]
async fn pg_delivery_net_on_final_trade_selection() {
    let Some(t) = test_db("on_final").await else {
        return;
    };
    let m = masters(&t.pool).await;
    let tr = trade(&t.pool, &m, 2 * PETI, 1).await;
    let a1 = peti(&t.pool, &m, tr, PETI - 2_000, m.do_new).await;
    let a2 = peti(&t.pool, &m, tr, PETI - 2_000, m.do_new).await;
    claim(&t.pool, "wamid.final1").await;
    claim(&t.pool, "wamid.final2").await;
    let svc = t.service(true, m.issuer);

    svc.handover(&ctx(Some("wamid.final1")), aids(&[a1]), HANDOVER)
        .await
        .unwrap();
    assert_eq!(counts(&t.pool).await.nets, 0, "T is not final yet");
    assert_eq!(
        row(&t.pool, a1).await,
        (
            "RELEASED".to_owned(),
            "2027-01-15".to_owned(),
            2,
            Some(m.do_new)
        )
    );
    assert_eq!(
        row(&t.pool, a2).await,
        (
            "COMMITTED".to_owned(),
            DO_DATE.to_owned(),
            1,
            Some(m.do_new)
        )
    );

    svc.handover(&ctx(Some("wamid.final2")), aids(&[a2]), HANDOVER)
        .await
        .unwrap();
    let net: (i64, i64, String) = sqlx::query_as(
        "SELECT id, net_e4, status FROM delivery_net WHERE do_id = $1 AND party_id = $2 AND commodity_id = $3",
    )
    .bind(m.do_new)
    .bind(m.party)
    .bind(m.silver)
    .fetch_one(&t.pool)
    .await
    .unwrap();
    assert_eq!((net.1, net.2.as_str()), (-2_000, "AWAIT_PICK"));
    let members: Vec<i64> =
        sqlx::query_scalar("SELECT trade_id FROM delivery_net_trade WHERE net_id = $1")
            .bind(net.0)
            .fetch_all(&t.pool)
            .await
            .unwrap();
    assert_eq!(members, vec![tr]);
    assert_eq!(
        t.ledger.actions(),
        vec!["allocation.handover", "allocation.handover"]
    );
    t.drop_schema().await;
}
