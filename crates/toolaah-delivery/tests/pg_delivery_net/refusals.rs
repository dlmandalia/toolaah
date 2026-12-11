//! Flag on, the refusals: R-1 (2030), R-5 (2033), 23505 on the net key (2033), a missing `msg_id`,
//! a NULL or mixed `do_id`, and the FR-55 over-delivery the refusing `PgNetFr55` rolls back. Every
//! one leaves the allocations as seeded and appends no event.

use toolaah_delivery::pg::{EXTRA_BILLING_CLOSED, EXTRA_BILLING_FIELD, EXTRA_BILLING_RULE};
use toolaah_ports::{Error, ErrorCode, FieldErr};

use super::support::{
    DO_DATE, HANDOVER, Masters, PETI, aids, alloc, claim, claim_state, counts, ctx, masters, peti,
    row, rows, seed_live_net, test_db, trade,
};

/// The booked row as seeded: COMMITTED on [`DO_DATE`], version 1, stamped `do_id`.
fn booked(do_id: Option<i64>) -> (String, String, i32, Option<i64>) {
    ("COMMITTED".to_owned(), DO_DATE.to_owned(), 1, do_id)
}

fn assert_refused(e: &Error, prefix: &str) {
    assert_eq!(e.code, ErrorCode::ReleasedLocked, "{e:?}");
    assert!(e.detail.starts_with(prefix), "{prefix}: {}", e.detail);
}

fn assert_field(e: &Error, path: &str) {
    assert_eq!(e.code, ErrorCode::Validation, "{e:?}");
    assert_eq!(
        e.fields.iter().map(|f| f.path.as_ref()).collect::<Vec<_>>(),
        vec![path]
    );
}

/// The competing handover of the 23505 case: its own trade 9 on the same party and commodity,
/// released under `do_id`, and its net + member, in one committed txn by the owner role.
fn winner(m: &Masters, do_id: i64) -> String {
    format!(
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
    )
}

/// AC 6 (R-1): a delivery trade's live net is PRICE_DIFF_AWAIT_FIX: 2030, nothing written.
#[tokio::test]
async fn pg_delivery_net_on_r1_price_diff_is_2030() {
    let Some(t) = test_db("on_r1").await else {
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
    seed_live_net(
        &t.pool,
        &m,
        m.do_old,
        &[(t1, -2_000)],
        "PRICE_DIFF_AWAIT_FIX",
    )
    .await;
    let a1 = peti(&t.pool, &m, t1, 2_000, m.do_new).await;
    claim(&t.pool, "wamid.r1").await;
    let before = counts(&t.pool).await;

    let e = t
        .service(true, m.issuer)
        .handover(&ctx(Some("wamid.r1")), aids(&[a1]), HANDOVER)
        .await
        .unwrap_err();

    assert_refused(&e, "2030 SHORT_PICK_REFUSED");
    assert_eq!(row(&t.pool, a1).await, booked(Some(m.do_new)));
    assert_eq!(counts(&t.pool).await, before);
    assert!(t.ledger.events().is_empty());
    assert_eq!(
        claim_state(&t.pool, "wamid.r1").await.as_deref(),
        Some("IN_PROGRESS")
    );
    t.drop_schema().await;
}

/// AC 7 (R-5): a net already exists on (DO, party, sell, commodity) and this delivery has a
/// `d_i <> 0` on it: 2033 on the fast path, 0 allocations written.
#[tokio::test]
async fn pg_delivery_net_on_r5_net_exists_is_2033() {
    let Some(t) = test_db("on_r5").await else {
        return;
    };
    let m = masters(&t.pool).await;
    let t9 = trade(&t.pool, &m, PETI, 9).await;
    alloc(
        &t.pool,
        &m,
        t9,
        PETI - 1_000,
        true,
        "RELEASED",
        Some(m.do_new),
    )
    .await;
    seed_live_net(&t.pool, &m, m.do_new, &[(t9, -1_000)], "AWAIT_PICK").await;
    let t1 = trade(&t.pool, &m, PETI, 1).await;
    let a1 = peti(&t.pool, &m, t1, PETI - 1_000, m.do_new).await;
    claim(&t.pool, "wamid.r5").await;
    let before = counts(&t.pool).await;

    let e = t
        .service(true, m.issuer)
        .handover(&ctx(Some("wamid.r5")), aids(&[a1]), HANDOVER)
        .await
        .unwrap_err();

    assert_refused(&e, "2033 NET_HANDOVER_DONE");
    assert_eq!(row(&t.pool, a1).await, booked(Some(m.do_new)));
    assert_eq!(counts(&t.pool).await, before);
    assert!(t.ledger.events().is_empty());
    t.drop_schema().await;
}

/// AC 8: a competing net on the key commits just before the step 6 INSERT: 23505 is 2033, and
/// nothing of this call remains (allocation booked, no member or credit row, no event).
#[tokio::test]
async fn pg_delivery_net_on_23505_on_net_key_is_2033() {
    let Some(t) = test_db("on_23505").await else {
        return;
    };
    let m = masters(&t.pool).await;
    let t1 = trade(&t.pool, &m, PETI, 1).await;
    let a1 = peti(&t.pool, &m, t1, PETI - 1_000, m.do_new).await;
    claim(&t.pool, "wamid.k23505").await;
    t.seed_before_net_insert(winner(&m, m.do_new));

    let e = t
        .service(true, m.issuer)
        .handover(&ctx(Some("wamid.k23505")), aids(&[a1]), HANDOVER)
        .await
        .unwrap_err();

    assert_refused(&e, "2033 NET_HANDOVER_DONE");
    assert!(
        !t.seed_pending(),
        "reached through the step 6 INSERT, not the fast path"
    );
    assert_eq!(row(&t.pool, a1).await, booked(Some(m.do_new)));
    let c = counts(&t.pool).await;
    assert_eq!(
        (c.released, c.nets, c.members, c.credits, c.asks),
        (1, 1, 1, 0, 0),
        "only the winner's rows"
    );
    let ours: i64 =
        sqlx::query_scalar("SELECT count(*) FROM delivery_net_trade WHERE trade_id = $1")
            .bind(t1)
            .fetch_one(&t.pool)
            .await
            .unwrap();
    assert_eq!(ours, 0);
    assert!(t.ledger.events().is_empty());
    assert_eq!(
        claim_state(&t.pool, "wamid.k23505").await.as_deref(),
        Some("IN_PROGRESS")
    );
    t.drop_schema().await;
}

/// AC 9: no `msg_id`: `VALIDATION` on `msg_id` before any database access or `Idem` call.
#[tokio::test]
async fn pg_delivery_net_on_msg_id_absent_is_validation() {
    let Some(t) = test_db("on_no_msg").await else {
        return;
    };
    let m = masters(&t.pool).await;
    let t1 = trade(&t.pool, &m, PETI, 1).await;
    let a1 = peti(&t.pool, &m, t1, PETI, m.do_new).await;

    let e = t
        .service(true, m.issuer)
        .handover(&ctx(None), aids(&[a1]), HANDOVER)
        .await
        .unwrap_err();

    assert_field(&e, "msg_id");
    assert!(e.detail.contains("idempotency key"), "{}", e.detail);
    assert_eq!(t.txs.load(std::sync::atomic::Ordering::SeqCst), 0, "no txn");
    assert_eq!(t.idem.calls(), 0);
    assert_eq!(counts(&t.pool).await.claims, 0);
    assert_eq!(row(&t.pool, a1).await, booked(Some(m.do_new)));
    t.drop_schema().await;
}

/// Flag on, empty or repeated allocations: the v053 `VALIDATION` on `allocations`, before any txn.
#[tokio::test]
async fn pg_delivery_net_on_empty_or_repeated_allocations_is_v053_validation() {
    let Some(t) = test_db("on_ids").await else {
        return;
    };
    let m = masters(&t.pool).await;
    let svc = t.service(true, m.issuer);
    let plain = t.plain();
    let wa = ctx(Some("wamid.ids"));
    for ids in [vec![], vec![5, 5]] {
        let got = svc.handover(&wa, aids(&ids), HANDOVER).await.unwrap_err();
        let want = plain.handover(&wa, aids(&ids), HANDOVER).await.unwrap_err();
        assert_eq!(got, want);
        assert_field(&got, "allocations");
    }
    assert_eq!(t.txs.load(std::sync::atomic::Ordering::SeqCst), 0, "no txn");
    assert_eq!(t.idem.calls(), 0);
    t.drop_schema().await;
}

/// Flag on, an unknown allocation: `NOT_FOUND` from the pre-read, before the `do_id` check.
#[tokio::test]
async fn pg_delivery_net_on_unknown_allocation_is_not_found() {
    let Some(t) = test_db("on_unknown").await else {
        return;
    };
    let m = masters(&t.pool).await;
    let t1 = trade(&t.pool, &m, PETI, 1).await;
    let a1 = alloc(&t.pool, &m, t1, PETI, true, "COMMITTED", None).await;

    let e = t
        .service(true, m.issuer)
        .handover(&ctx(Some("wamid.unknown")), aids(&[a1, a1 + 100]), HANDOVER)
        .await
        .unwrap_err();

    assert_eq!(e.code, ErrorCode::NotFound);
    assert_eq!(t.idem.calls(), 0);
    assert_eq!(row(&t.pool, a1).await, booked(None));
    t.drop_schema().await;
}

/// AC 10: one allocation has no DO stamped: `VALIDATION` on `do_id`, nothing written.
#[tokio::test]
async fn pg_delivery_net_on_do_id_null_is_validation() {
    let Some(t) = test_db("on_do_null").await else {
        return;
    };
    let m = masters(&t.pool).await;
    let t1 = trade(&t.pool, &m, 2 * PETI, 1).await;
    peti(&t.pool, &m, t1, PETI, m.do_new).await;
    alloc(&t.pool, &m, t1, PETI, true, "COMMITTED", None).await;
    let before = rows(&t.pool).await;
    let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM allocation ORDER BY id")
        .fetch_all(&t.pool)
        .await
        .unwrap();

    let e = t
        .service(true, m.issuer)
        .handover(&ctx(Some("wamid.do_null")), aids(&ids), HANDOVER)
        .await
        .unwrap_err();

    assert_field(&e, "do_id");
    assert!(e.detail.contains("no DO"), "{}", e.detail);
    assert_eq!(t.idem.calls(), 0);
    assert_eq!(rows(&t.pool).await, before);
    assert!(t.ledger.events().is_empty());
    t.drop_schema().await;
}

/// AC 11: the allocations carry two different DOs: `VALIDATION` on `do_id`, nothing written.
#[tokio::test]
async fn pg_delivery_net_on_mixed_do_id_is_validation() {
    let Some(t) = test_db("on_do_mixed").await else {
        return;
    };
    let m = masters(&t.pool).await;
    let t1 = trade(&t.pool, &m, 2 * PETI, 1).await;
    let a1 = peti(&t.pool, &m, t1, PETI, m.do_new).await;
    let a2 = peti(&t.pool, &m, t1, PETI, m.do_other).await;
    let before = rows(&t.pool).await;

    let e = t
        .service(true, m.issuer)
        .handover(&ctx(Some("wamid.do_mixed")), aids(&[a1, a2]), HANDOVER)
        .await
        .unwrap_err();

    assert_field(&e, "do_id");
    assert!(e.detail.contains("more than one DO"), "{}", e.detail);
    assert_eq!(t.idem.calls(), 0);
    assert_eq!(rows(&t.pool).await, before);
    assert!(t.ledger.events().is_empty());
    t.drop_schema().await;
}

/// AC 12: a non-member trade (not final: another booked allocation is left) is delivered 0.2 kg
/// above its qty. The refusing `PgNetFr55` returns the `EXTRA_BILLING_CLOSED` validation and the
/// whole handover rolls back: no `delivery_net*`, `excess_entry` or `invoice_line` row, no event.
#[tokio::test]
async fn pg_delivery_net_on_fr55_over_delivery_rolls_back() {
    let Some(t) = test_db("on_fr55").await else {
        return;
    };
    let m = masters(&t.pool).await;
    let t1 = trade(&t.pool, &m, PETI, 1).await;
    let a1 = peti(&t.pool, &m, t1, PETI + 2_000, m.do_new).await;
    peti(&t.pool, &m, t1, PETI, m.do_new).await;
    claim(&t.pool, "wamid.fr55").await;
    let before = counts(&t.pool).await;
    let rows_before = rows(&t.pool).await;

    let e = t
        .service(true, m.issuer)
        .handover(&ctx(Some("wamid.fr55")), aids(&[a1]), HANDOVER)
        .await
        .unwrap_err();

    let mut want = Error::new(ErrorCode::Validation, EXTRA_BILLING_CLOSED);
    want.fields
        .push(FieldErr::new(EXTRA_BILLING_FIELD, EXTRA_BILLING_RULE));
    assert_eq!(e, want);
    assert_eq!(rows(&t.pool).await, rows_before);
    assert_eq!(counts(&t.pool).await, before);
    assert!(t.ledger.events().is_empty());
    assert_eq!(
        claim_state(&t.pool, "wamid.fr55").await.as_deref(),
        Some("IN_PROGRESS")
    );
    t.drop_schema().await;
}
