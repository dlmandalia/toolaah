//! G-61-4 (guards §2): as `toolaah_app`, UPDATE / DELETE on a child or the net, a member INSERT
//! from a later transaction, a second net on the key, backward and skipped status moves, a second
//! ISSUED note, a second event per (net, trade, kind) and a second OPEN ask per net all fail. One
//! allowed move (SP > CF) is the positive control.

use crate::fixture::{
    KG, Member, Net, commodity, credit_sql, move_sql, net, party, sell, settle_sql, short_net,
    status, try_net,
};
use crate::harness::{exec, expect_denied, expect_err, run, scalar};

/// A short net with a member, a credit and an invoice link, seeded as the owner: one row in each
/// child table. Returns `(net, trade)`.
async fn seeded(su: &mut sqlx::PgConnection) -> (i64, i64) {
    let a = party(su, "A").await;
    let silver = commodity(su, "silver").await;
    let (n, t) = short_net(su, a, silver, 101, 3000).await;
    exec(su, &credit_sql(n, t, 1, 1000)).await.unwrap();
    exec(
        su,
        &format!(
            "insert into delivery_net_invoice (net_id, invoice_chain_root_id) values ({n}, 77)"
        ),
    )
    .await
    .unwrap();
    (n, t)
}

/// UPDATE and DELETE of each child row, and DELETE of the net, as `toolaah_app`: `42501` (the
/// REVOKE; `trg_net_immut` is the layer under it). Every row is still there afterwards.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn g61_4_child_update_delete_denied() {
    run("g61_4_child", |db| async move {
        let mut su = db.su().await;
        let (n, _) = seeded(&mut su).await;
        let mut app = db.app().await;
        for (table, set) in [
            ("delivery_net_trade", "resid_e4 = 0"),
            ("delivery_net_credit", "credit_e4 = 1"),
            ("delivery_net_invoice", "invoice_chain_root_id = 78"),
        ] {
            expect_denied(exec(&mut app, &format!("update {table} set {set} where net_id = {n}")).await);
            expect_denied(exec(&mut app, &format!("delete from {table} where net_id = {n}")).await);
            expect_denied(exec(&mut app, &format!("truncate {table}")).await);
        }
        expect_denied(exec(&mut app, &format!("delete from delivery_net where id = {n}")).await);
        let counts = scalar(
            &mut su,
            "select (select count(*) from delivery_net) * 1000 + (select count(*) from delivery_net_trade) * 100 \
             + (select count(*) from delivery_net_credit) * 10 + (select count(*) from delivery_net_invoice)",
        )
        .await;
        assert_eq!(counts, 1111, "net, member, credit and link rows unchanged");
        assert_eq!(
            scalar(&mut su, "select resid_e4 + (select credit_e4 from delivery_net_credit) from delivery_net_trade").await,
            3000 + 1000,
            "member and credit values unchanged"
        );
    })
    .await;
}

/// A valid member (sell, same party, commodity, RELEASED peti allocation on the DO) inserted after
/// the net committed: `P0001 toolaah:net_immut` (`trg_dnt_member`, other xid).
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn g61_4_member_insert_from_other_xid() {
    run("g61_4_xid", |db| async move {
        let mut su = db.su().await;
        let a = party(&mut su, "A").await;
        let silver = commodity(&mut su, "silver").await;
        let (n, _) = short_net(&mut su, a, silver, 101, 3000).await;
        let late = sell(&mut su, a, silver, 5 * KG, 5 * KG, 101).await;
        let res = exec(
            &mut db.app().await,
            &format!(
                "insert into delivery_net_trade (net_id, trade_id, petis, w_e4, d_e4, resid_e4) \
                 values ({n}, {late}, 1, {}, 0, 0)",
                5 * KG
            ),
        )
        .await;
        expect_err(res, "P0001", "toolaah:net_immut");
        assert_eq!(
            scalar(
                &mut su,
                &format!("select count(*) from delivery_net_trade where net_id = {n}")
            )
            .await,
            1
        );
    })
    .await;
}

/// A second net on the same DO + party + side + commodity, with its own valid member:
/// `23505 delivery_net_do_party_side_commodity_key` at the net INSERT; no second net row.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn g61_4_second_net_same_key() {
    run("g61_4_key", |db| async move {
        let mut su = db.su().await;
        let a = party(&mut su, "A").await;
        let silver = commodity(&mut su, "silver").await;
        short_net(&mut su, a, silver, 101, 3000).await;
        let t = sell(&mut su, a, silver, 5 * KG, 5 * KG, 101).await;
        let res = try_net(
            &mut db.app().await,
            &Net::new(101, a, silver, 0, vec![Member::new(t, 5 * KG)]),
        )
        .await;
        expect_err(res, "23505", "delivery_net_do_party_side_commodity_key");
        assert_eq!(
            scalar(&mut su, "select count(*) from delivery_net").await,
            1
        );
    })
    .await;
}

/// The allowed move AWAIT_PICK > CARRIED as `toolaah_app` commits (positive control, guards §2
/// "listed moves").
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn g61_4_allowed_move_sp_to_cf() {
    run("g61_4_allowed", |db| async move {
        let mut su = db.su().await;
        let a = party(&mut su, "A").await;
        let silver = commodity(&mut su, "silver").await;
        let (n, _) = short_net(&mut su, a, silver, 101, 3000).await;
        exec(&mut db.app().await, &move_sql(n, "CARRIED"))
            .await
            .unwrap();
        assert_eq!(status(&mut su, n).await, "CARRIED");
    })
    .await;
}

/// Backward (CARRIED > AWAIT_PICK, SETTLED > PRICE_DIFF_AWAIT_FIX) and skipped (AWAIT_PICK >
/// SETTLED, NET_ZERO > FULFILLED) moves: `P0001 toolaah:net_immut` (`trg_dn_transition`); the
/// status is unchanged.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn g61_4_backward_and_skipped_status() {
    run("g61_4_status", |db| async move {
        let mut su = db.su().await;
        let a = party(&mut su, "A").await;
        let silver = commodity(&mut su, "silver").await;
        let (cf, _) = short_net(&mut su, a, silver, 101, 3000).await;
        let (sp, _) = short_net(&mut su, a, silver, 102, 3000).await;
        let (st, _) = short_net(&mut su, a, silver, 103, 3000).await;
        let z_trade = sell(&mut su, a, silver, 5 * KG, 5 * KG, 104).await;
        let z = net(
            &mut su,
            &Net::new(104, a, silver, 0, vec![Member::new(z_trade, 5 * KG)]),
        )
        .await;
        let mut app = db.app().await;
        exec(&mut app, &move_sql(cf, "CARRIED")).await.unwrap();
        exec(&mut app, &move_sql(st, "PRICE_DIFF_AWAIT_FIX"))
            .await
            .unwrap();
        exec(&mut app, &settle_sql(st)).await.unwrap();
        for (n, to, was) in [
            (cf, "AWAIT_PICK", "CARRIED"),
            (st, "PRICE_DIFF_AWAIT_FIX", "SETTLED"),
            (sp, "SETTLED", "AWAIT_PICK"),
            (z, "FULFILLED", "NET_ZERO"),
        ] {
            let res = exec(&mut app, &move_sql(n, to)).await;
            expect_err(res, "P0001", "toolaah:net_immut");
            assert_eq!(
                status(&mut su, n).await,
                was,
                "{was} > {to} left the status"
            );
        }
    })
    .await;
}

/// A second ISSUED note for one net: `23505 ux_note_net_issued`. The first ISSUED net note is
/// seeded as the owner; the second is the attack.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn g61_4_second_issued_note_per_net() {
    run("g61_4_note", |db| async move {
        let mut su = db.su().await;
        let a = party(&mut su, "A").await;
        let silver = commodity(&mut su, "silver").await;
        let (n, _) = short_net(&mut su, a, silver, 101, 3000).await;
        exec(
            &mut su,
            "insert into issuer (legal_co, gstin, fy_series) values ('LKS', 'G1', '2026-27')",
        )
        .await
        .unwrap();
        let note = |no: &str| {
            format!(
                "insert into note (issuer_id, fy, kind, status, amount_rupee, net_id, net_kind, linked_inv_no) \
                 values (1, '2026-27', 'CN', 'ISSUED', 400, {n}, 'NET_SHORT', '{no}')"
            )
        };
        exec(&mut su, &note("INV-1")).await.unwrap();
        let res = exec(&mut db.app().await, &note("INV-2")).await;
        expect_err(res, "23505", "ux_note_net_issued");
        assert_eq!(scalar(&mut su, &format!("select count(*) from note where net_id = {n}")).await, 1);
    })
    .await;
}

/// A second FR-162 event for the same (net, trade, kind): `23505 ux_event_net`. The first one
/// commits as `toolaah_app` (allowed direction).
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn g61_4_second_event_per_net_trade_kind() {
    run("g61_4_event", |db| async move {
        let mut su = db.su().await;
        let a = party(&mut su, "A").await;
        let silver = commodity(&mut su, "silver").await;
        let (n, t) = short_net(&mut su, a, silver, 101, 3000).await;
        let event = |seq: i64| {
            format!(
                "insert into event (seq, prev_hash, hash, at, actor, source, action, object_type, \
                 object_id, after, version) values ({seq}, decode(repeat('00', 32), 'hex'), \
                 decode(repeat('11', 32), 'hex'), now(), 'system', 'system', 'extra_short_settlement', \
                 'trade', '{t}', '{{\"net_id\": {n}, \"kind\": \"SHORT_CARRY_FWD\"}}', 1)"
            )
        };
        let mut app = db.app().await;
        exec(&mut app, &event(1)).await.unwrap();
        expect_err(exec(&mut app, &event(2)).await, "23505", "ux_event_net");
        assert_eq!(scalar(&mut su, "select count(*) from event").await, 1);
    })
    .await;
}

/// A second OPEN net ask (`net_fix` after an OPEN `carry_settle`) on one net: `23505
/// ux_ask_open_net`. The first one commits as `toolaah_app` (allowed direction).
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn g61_4_second_open_ask_per_net() {
    run("g61_4_ask", |db| async move {
        let mut su = db.su().await;
        let a = party(&mut su, "A").await;
        let silver = commodity(&mut su, "silver").await;
        let (n, _) = short_net(&mut su, a, silver, 101, 3000).await;
        let ask = |q: &str, kind: &str| {
            format!(
                "insert into ask (q_no, kind, chat_jid, payload, state) \
                 values ('{q}', '{kind}', 'ops@g.us', '{{\"net_id\": \"{n}\"}}', 'OPEN')"
            )
        };
        let mut app = db.app().await;
        exec(&mut app, &ask("Q1", "carry_settle")).await.unwrap();
        expect_err(
            exec(&mut app, &ask("Q2", "net_fix")).await,
            "23505",
            "ux_ask_open_net",
        );
        expect_err(
            exec(&mut app, &ask("Q3", "carry_settle")).await,
            "23505",
            "ux_ask_open_net",
        );
        assert_eq!(
            scalar(&mut su, "select count(*) from ask where state = 'OPEN'").await,
            1
        );
    })
    .await;
}
