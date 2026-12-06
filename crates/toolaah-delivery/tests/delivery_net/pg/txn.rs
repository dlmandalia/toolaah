//! The delivery txn on a real schema: A20 positive (net committed, `trg_dn_sums` passes, DO
//! stamped), 23505 on the net key -> 2033 with 0 rows (R-5, G-61-8), credit to FULFILLED with the
//! `carry_settle` expire (G-61-5), and PD -> 2030 with 0 rows (R-1).

use toolaah_delivery::delivery_net::{DeliveryNetError, DeliveryNetReq};
use toolaah_ports::Mono;
use toolaah_types::{AllocationId, DocId, TradeId};

use super::support::{Counts, Masters, claim, counts, masters, peti, test_db, trade};
use crate::{AT, HANDOVER_DATE, KEY, PETI, ctx};

fn req(m: &Masters, allocs: &[i64], finals: &[i64]) -> DeliveryNetReq {
    DeliveryNetReq {
        key: KEY.to_owned(),
        t0: Mono::from_duration(std::time::Duration::ZERO),
        ctx: ctx(),
        at: AT,
        do_id: DocId::new(m.do_new),
        allocations: allocs.iter().copied().map(AllocationId::new).collect(),
        delivery_date: HANDOVER_DATE,
        final_trades: finals.iter().copied().map(TradeId::new).collect(),
    }
}

/// `(state, do_id, version)` of an allocation.
async fn alloc_row(pool: &sqlx::PgPool, id: i64) -> (String, Option<i64>, i32) {
    sqlx::query_as("SELECT state, do_id, version FROM allocation WHERE id = $1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// Owner-role seed, one committed txn: trade 1 is the one member of a live net of the old DO, 0.2
/// kg short (`status` reached through the allowed transition), with its OPEN `carry_settle` ask.
async fn seed_live_net(pool: &sqlx::PgPool, m: &Masters, t1: i64, status: &str) -> i64 {
    let mut c = pool.begin().await.unwrap();
    let net: i64 = sqlx::query_scalar(
        "INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status) \
         VALUES ($1, $2, 'sell', $3, -2000, 1, 300000, 'AWAIT_PICK') RETURNING id",
    )
    .bind(m.do_old)
    .bind(m.party)
    .bind(m.silver)
    .fetch_one(&mut *c)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO delivery_net_trade (net_id, trade_id, petis, w_e4, d_e4, resid_e4) \
         VALUES ($1, $2, 1, 300000, -2000, 2000)",
    )
    .bind(net)
    .bind(t1)
    .execute(&mut *c)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO ask (q_no, kind, chat_jid, payload, state) \
         VALUES ('Q-001', 'carry_settle', 'jid', jsonb_build_object('net_id', $1::bigint), 'OPEN')",
    )
    .bind(net)
    .execute(&mut *c)
    .await
    .unwrap();
    c.commit().await.unwrap();
    if status != "AWAIT_PICK" {
        sqlx::query("UPDATE delivery_net SET status = $2 WHERE id = $1")
            .bind(net)
            .bind(status)
            .execute(pool)
            .await
            .unwrap();
    }
    net
}

/// A20 positive (Q-2): a final +0.2 kg delivery creates the net in the same txn as the release:
/// `trg_dnt_member` accepts the member (allocation stamped with the net's DO, RELEASED), and
/// `trg_dn_sums` passes at COMMIT. The `net_fix` ask is keyed by `net_id` only; claim DONE; one
/// handover event.
#[tokio::test]
async fn delivery_net_pg_a20_net_commits_with_do_stamped() {
    let Some(t) = test_db("a20").await else {
        return;
    };
    let m = masters(&t.pool).await;
    let t1 = trade(&t.pool, &m, PETI, 1).await;
    let a1 = peti(&t.pool, &m, t1, PETI + 2_000, "COMMITTED", None).await;
    claim(&t.pool, KEY).await;

    t.flow(m.issuer)
        .deliver(&req(&m, &[a1], &[t1]))
        .await
        .unwrap();

    assert_eq!(
        alloc_row(&t.pool, a1).await,
        ("RELEASED".to_owned(), Some(m.do_new), 2)
    );
    let net: (i64, i64, i64, i32, i64, String) = sqlx::query_as(
        "SELECT id, do_id, net_e4, petis, w_e4, status FROM delivery_net WHERE party_id = $1 AND commodity_id = $2",
    )
    .bind(m.party)
    .bind(m.silver)
    .fetch_one(&t.pool)
    .await
    .unwrap();
    assert_eq!(
        (net.1, net.2, net.3, net.4, net.5.as_str()),
        (m.do_new, 2_000, 1, PETI, "AWAIT_FIX")
    );
    let member: (i64, i32, i64, i64, i64) = sqlx::query_as(
        "SELECT trade_id, petis, w_e4, d_e4, resid_e4 FROM delivery_net_trade WHERE net_id = $1",
    )
    .bind(net.0)
    .fetch_one(&t.pool)
    .await
    .unwrap();
    assert_eq!(member, (t1, 1, PETI, 2_000, 0));
    let ask: (String, String, bool, String) =
        sqlx::query_as("SELECT kind, payload->>'net_id', payload ? 'trade_id', state FROM ask")
            .fetch_one(&t.pool)
            .await
            .unwrap();
    assert_eq!(
        ask,
        (
            "net_fix".to_owned(),
            net.0.to_string(),
            false,
            "OPEN".to_owned()
        )
    );
    let claim_state: String = sqlx::query_scalar("SELECT state FROM msg_claim WHERE key = $1")
        .bind(KEY)
        .fetch_one(&t.pool)
        .await
        .unwrap();
    assert_eq!(claim_state, "DONE");
    // M26: the member reads pending 0 (0216 resid term).
    let pending: i64 =
        sqlx::query_scalar("SELECT pending FROM trade_delivery_v WHERE trade_id = $1")
            .bind(t1)
            .fetch_one(&t.pool)
            .await
            .unwrap();
    assert_eq!(pending, 0);
    assert_eq!(t.ledger.actions(), vec!["allocation.handover"]);
    assert!(
        t.fr55.calls.lock().unwrap().is_empty(),
        "M3: no FR-55 for the new member"
    );
    t.drop_schema().await;
}

/// R-5 / G-61-8 (the 23505 arm): a concurrent handover commits a net on the same (DO, party, sell,
/// commodity) key after this txn's step 3 read. The step 6 INSERT fails with 23505 on
/// `delivery_net_do_party_side_commodity_key`: 2033, and the whole txn is gone: 0 new RELEASED
/// allocations, 0 new `delivery_net*` rows, 0 credit, 0 ask, 0 outbox, claim still IN_PROGRESS.
#[tokio::test]
async fn delivery_net_pg_23505_on_net_key_is_2033_with_zero_rows() {
    let Some(t) = test_db("k23505").await else {
        return;
    };
    let m = masters(&t.pool).await;
    let t1 = trade(&t.pool, &m, PETI, 1).await;
    let a1 = peti(&t.pool, &m, t1, PETI + 2_000, "COMMITTED", None).await;
    claim(&t.pool, KEY).await;
    // The winner: its own trade 9 on the same party and commodity, released under the same DO,
    // and its net + member, in one committed txn by the owner role.
    t.seed_before_net_insert(format!(
        "BEGIN; DO $$ DECLARE t bigint; r bigint; b bigint; n bigint; BEGIN \
         INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
             tax_profile, price_state, serial, ref, source, trade_day) \
             VALUES ('sell', 'silver', 'OUTRIGHT', {party}, {silver}, 300000, '{{}}'::jsonb, 'OPEN_PRICED', 9, \
             'S-9', 'ui', DATE '2026-12-01') RETURNING id INTO t; \
         INSERT INTO receipt (trade_id, received_at) VALUES (t, now()) RETURNING id INTO r; \
         INSERT INTO bar (commodity_id, lot, seq, weight, receipt_id, brand, supplier_party_id) \
             VALUES ({silver}, 'seed-9', 1, 301000, r, 'MMTC', {party}) RETURNING id INTO b; \
         INSERT INTO allocation (bar_id, trade_id, state, delivery_date, package_qty, do_id) \
             VALUES (b, t, 'RELEASED', DATE '2026-12-02', 300000, {do_id}); \
         INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status) \
             VALUES ({do_id}, {party}, 'sell', {silver}, 1000, 1, 300000, 'AWAIT_FIX') RETURNING id INTO n; \
         INSERT INTO delivery_net_trade (net_id, trade_id, petis, w_e4, d_e4, resid_e4) \
             VALUES (n, t, 1, 300000, 1000, 0); \
         END $$; COMMIT;",
        party = m.party,
        silver = m.silver,
        do_id = m.do_new,
    ));

    let err = t
        .flow(m.issuer)
        .deliver(&req(&m, &[a1], &[t1]))
        .await
        .unwrap_err();
    assert_eq!(err, DeliveryNetError::HandoverDone);
    assert_eq!(err.code(), 2033);
    assert!(
        !t.seed_pending(),
        "reached through the step 6 INSERT, not the fast path"
    );

    // Only the winner's rows exist.
    assert_eq!(
        counts(&t.pool).await,
        Counts {
            released: 1,
            nets: 1,
            members: 1,
            credits: 0,
            links: 0,
            asks: 0,
            outbox: 0,
        }
    );
    assert_eq!(
        alloc_row(&t.pool, a1).await,
        ("COMMITTED".to_owned(), None, 1)
    );
    let ours: i64 =
        sqlx::query_scalar("SELECT count(*) FROM delivery_net_trade WHERE trade_id = $1")
            .bind(t1)
            .fetch_one(&t.pool)
            .await
            .unwrap();
    assert_eq!(ours, 0);
    let claim_state: String = sqlx::query_scalar("SELECT state FROM msg_claim WHERE key = $1")
        .bind(KEY)
        .fetch_one(&t.pool)
        .await
        .unwrap();
    assert_eq!(claim_state, "IN_PROGRESS");
    assert!(t.ledger.actions().is_empty());
    t.drop_schema().await;
}

/// R-1 a + G-61-5: a later DO delivers the missing 0.2 kg of trade 1, a member of a live SP net.
/// It is credit-only (R-1 b, no new net): one credit row keyed by the new DO, the net goes
/// AWAIT_PICK > FULFILLED (`trg_dnc_cap`, `trg_dn_transition` accept), its `carry_settle` ask is
/// EXPIRED, and the trade reads pending 0.
#[tokio::test]
async fn delivery_net_pg_credit_to_fulfilled_expires_carry_settle_ask() {
    let Some(t) = test_db("credit_fu").await else {
        return;
    };
    let m = masters(&t.pool).await;
    let t1 = trade(&t.pool, &m, PETI, 1).await;
    peti(&t.pool, &m, t1, PETI - 2_000, "RELEASED", Some(m.do_old)).await;
    let net = seed_live_net(&t.pool, &m, t1, "AWAIT_PICK").await;
    let a1 = peti(&t.pool, &m, t1, 2_000, "COMMITTED", None).await;
    claim(&t.pool, KEY).await;

    t.flow(m.issuer)
        .deliver(&req(&m, &[a1], &[t1]))
        .await
        .unwrap();

    let credit: (i64, i64, i64, i64) =
        sqlx::query_as("SELECT net_id, trade_id, receipt_id, credit_e4 FROM delivery_net_credit")
            .fetch_one(&t.pool)
            .await
            .unwrap();
    assert_eq!(credit, (net, t1, m.do_new, 2_000));
    let status: String = sqlx::query_scalar("SELECT status FROM delivery_net WHERE id = $1")
        .bind(net)
        .fetch_one(&t.pool)
        .await
        .unwrap();
    assert_eq!(status, "FULFILLED");
    let ask: String = sqlx::query_scalar("SELECT state FROM ask WHERE payload->>'net_id' = $1")
        .bind(net.to_string())
        .fetch_one(&t.pool)
        .await
        .unwrap();
    assert_eq!(ask, "EXPIRED");
    let nets: i64 = sqlx::query_scalar("SELECT count(*) FROM delivery_net")
        .fetch_one(&t.pool)
        .await
        .unwrap();
    assert_eq!(nets, 1, "credit-only: no second net for a live member");
    assert_eq!(
        alloc_row(&t.pool, a1).await,
        ("RELEASED".to_owned(), Some(m.do_new), 2)
    );
    t.drop_schema().await;
}

/// R-1: a delivery on a member of a PRICE_DIFF_AWAIT_FIX net is 2030 with 0 rows changed.
#[tokio::test]
async fn delivery_net_pg_pd_net_is_2030_with_zero_rows() {
    let Some(t) = test_db("pd").await else {
        return;
    };
    let m = masters(&t.pool).await;
    let t1 = trade(&t.pool, &m, PETI, 1).await;
    peti(&t.pool, &m, t1, PETI - 2_000, "RELEASED", Some(m.do_old)).await;
    let net = seed_live_net(&t.pool, &m, t1, "PRICE_DIFF_AWAIT_FIX").await;
    let a1 = peti(&t.pool, &m, t1, 2_000, "COMMITTED", None).await;
    claim(&t.pool, KEY).await;
    let before = counts(&t.pool).await;

    let err = t
        .flow(m.issuer)
        .deliver(&req(&m, &[a1], &[t1]))
        .await
        .unwrap_err();
    assert_eq!(err, DeliveryNetError::Refused);
    assert_eq!(err.code(), 2030);
    assert_eq!(counts(&t.pool).await, before);
    assert_eq!(
        alloc_row(&t.pool, a1).await,
        ("COMMITTED".to_owned(), None, 1)
    );
    let status: String = sqlx::query_scalar("SELECT status FROM delivery_net WHERE id = $1")
        .bind(net)
        .fetch_one(&t.pool)
        .await
        .unwrap();
    assert_eq!(status, "PRICE_DIFF_AWAIT_FIX");
    t.drop_schema().await;
}
