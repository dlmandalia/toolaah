//! The read path, read as `toolaah_app`: G-61-5 read part (members read pending 0 in every net
//! state; a fulfilled net leaves the live set), G-61-7 read part (the working-line fixture) and A16
//! (a) read part (two live nets share a trade; the FR-157 report through `PgReportStore` and
//! `REPORT_SQL` shows it once). Since CR-062 the report follows LLD api §7 (ADR-032): every
//! live-net member with an alloc share is in it, at pending = its `delivery_net_alloc_v` share.

use sqlx::PgConnection;
use toolaah_read::pending_delivery::{GroupRow, ReportStore, ReportTx};
use toolaah_read::pg::PgReportStore;

use crate::fixture::{
    KG, Member, Net, commodity, credit_sql, deliver, move_sql, net, party, sell, settle_sql,
};
use crate::harness::{TestDb, exec, run, scalar};

/// A net on `do_id` of two members: T1 qty 5 kg with `5 kg + d1` delivered and T2 qty 5 kg with
/// `5 kg + d2` delivered (`d2 <= 0`), `w_e4` 5 kg each, `resid_e4` the shortfall. Returns
/// `(net, t1, t2)`.
async fn pair(
    su: &mut PgConnection,
    party: i64,
    silver: i64,
    do_id: i64,
    d1: i64,
    d2: i64,
) -> (i64, i64, i64) {
    let t1 = sell(su, party, silver, 5 * KG, 5 * KG + d1, do_id).await;
    let t2 = sell(su, party, silver, 5 * KG, 5 * KG + d2, do_id).await;
    let members = vec![
        Member {
            trade: t1,
            w: 5 * KG,
            d: d1,
            resid: (-d1).max(0),
        },
        Member {
            trade: t2,
            w: 5 * KG,
            d: d2,
            resid: (-d2).max(0),
        },
    ];
    (
        net(su, &Net::new(do_id, party, silver, d1 + d2, members)).await,
        t1,
        t2,
    )
}

/// One committed FR-157 report transaction on a `toolaah_app` pool: the rows for `party`.
async fn report(db: &TestDb, party: i64) -> Vec<GroupRow> {
    let store = PgReportStore::new(db.app_pool().await);
    let mut tx = store.begin().await.unwrap();
    let rows = tx.report_rows(Some(party)).await.unwrap();
    tx.commit().await.unwrap();
    rows
}

/// Nets in NET_ZERO, AWAIT_FIX (net > 0), CARRIED and SETTLED: every member reads
/// `trade_delivery_v.pending = 0`. A carried net filled by a later delivery and credit moves to
/// FULFILLED: no `delivery_net_alloc_v` row is left, its members read pending 0, and the FR-157
/// report (§7) shows the non-member trade (2 kg, 1 kg delivered, 1 kg pending) and the two members
/// of the still-live carried net (10 kg, 9.7 kg delivered, alloc 0.1 kg each): 12 / 10.7 / 1.2 kg,
/// each trade once.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn g61_5_members_pending_zero_and_fulfilled_gone() {
    run("g61_5", |db| async move {
        let mut su = db.su().await;
        let a = party(&mut su, "A").await;
        let silver = commodity(&mut su, "silver").await;
        let (z, ..) = pair(&mut su, a, silver, 101, 1000, -1000).await;
        let (ef, ..) = pair(&mut su, a, silver, 102, 3000, -1000).await;
        let (cf, ..) = pair(&mut su, a, silver, 103, 1000, -3000).await;
        let (st, ..) = pair(&mut su, a, silver, 104, 1000, -3000).await;
        let (fu, _, fu_t2) = pair(&mut su, a, silver, 105, 1000, -3000).await;
        sell(&mut su, a, silver, 2 * KG, KG, 106).await;
        let mut app = db.app().await;
        exec(&mut app, &move_sql(cf, "CARRIED")).await.unwrap();
        exec(&mut app, &move_sql(st, "PRICE_DIFF_AWAIT_FIX"))
            .await
            .unwrap();
        exec(&mut app, &settle_sql(st)).await.unwrap();
        exec(&mut app, &move_sql(fu, "CARRIED")).await.unwrap();
        let statuses = scalar(
            &mut app,
            &format!(
                "select count(*) from delivery_net where (id, status) in (({z}, 'NET_ZERO'), \
                 ({ef}, 'AWAIT_FIX'), ({cf}, 'CARRIED'), ({st}, 'SETTLED'), ({fu}, 'CARRIED'))"
            ),
        )
        .await;
        assert_eq!(
            statuses, 5,
            "net 0, net > 0, carried, settled and the carried net to fill"
        );

        let member_pending = "select count(*) from delivery_net_trade m \
             join trade_delivery_v d on d.trade_id = m.trade_id where d.pending <> 0";
        assert_eq!(
            scalar(&mut app, member_pending).await,
            0,
            "member pending before the fill"
        );

        // The later delivery on T2 fills the carried net: credit 0.2 (the whole short), CF > FU.
        deliver(&mut su, fu_t2, 3000, Some(107)).await;
        exec(&mut app, &credit_sql(fu, fu_t2, 1, 2000))
            .await
            .unwrap();
        exec(&mut app, &move_sql(fu, "FULFILLED")).await.unwrap();
        assert_eq!(
            scalar(
                &mut app,
                &format!("select count(*) from delivery_net_alloc_v where net_id = {fu}")
            )
            .await,
            0,
            "a fulfilled net leaves the live set"
        );
        assert_eq!(
            scalar(&mut app, member_pending).await,
            0,
            "member pending after the fill"
        );

        let rows = report(&db, a).await;
        let dated: Vec<&GroupRow> = rows
            .iter()
            .filter(|r| !r.g_party && !r.g_commodity && !r.g_date)
            .collect();
        assert_eq!(
            dated.len(),
            1,
            "one date row: the non-member and the carried net's members, {rows:?}"
        );
        assert_eq!(
            (dated[0].booked, dated[0].delivered, dated[0].pending),
            (12 * KG, 107_000, 12_000)
        );
        let grand = rows.iter().find(|r| r.g_party && r.side == "sell").unwrap();
        assert_eq!(
            (grand.booked, grand.pending),
            (12 * KG, 12_000),
            "nothing counted twice"
        );
    })
    .await;
}

/// T1 qty 5 / 5.1 delivered and T2 qty 5 / 4.7 in one live net: delivered (LEAST(delivered, qty))
/// 9.7, pending (the net's `alloc_e4`) 0.2, netted 0.1, `booked - delivered - netted = pending`
/// exactly, members read pending 0 in `trade_delivery_v`, and no figure is negative.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn g61_7_working_line_identity() {
    run("g61_7", |db| async move {
        let mut su = db.su().await;
        let a = party(&mut su, "A").await;
        let silver = commodity(&mut su, "silver").await;
        let (n, t1, t2) = pair(&mut su, a, silver, 101, 1000, -3000).await;
        let row: (i64, i64, i64, i64, i64) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "select sum(t.qty)::bigint, sum(least(d.delivered_qty, t.qty))::bigint, sum(d.pending)::bigint, \
             (select sum(alloc_e4)::bigint from delivery_net_alloc_v where net_id = {n}), \
             (select min(alloc_e4) from delivery_net_alloc_v where net_id = {n}) \
             from trade t join trade_delivery_v d on d.trade_id = t.id where t.id in ({t1}, {t2})"
        )))
        .fetch_one(&mut db.app().await)
        .await
        .unwrap();
        let (booked, delivered, member_pending, pending, min_alloc) = row;
        let netted = booked - delivered - pending;
        assert_eq!((booked, delivered, pending, netted), (100_000, 97_000, 2000, 1000));
        assert_eq!(booked - delivered - netted, pending, "identity");
        assert_eq!(member_pending, 0, "members read pending 0");
        assert!(
            delivered >= 0 && pending >= 0 && netted >= 0 && min_alloc >= 0,
            "negative figure: {row:?}"
        );
    })
    .await;
}

/// Two live nets (DO 1 and DO 2) share T (qty 10, 6 delivered, resid 3 and 2): `trade_delivery_v`
/// has one row for T with pending 10 - 6 - max(3, 2) = 1. Each net also has a fully delivered U
/// (qty 5). The FR-157 report through `PgReportStore` (§7) shows T, U1 and U2 once each in one date
/// row: booked 20, delivered 16, pending the alloc shares T 0.0667 + 0.1333, U1 0.0333, U2 0.0667.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn a16_shared_trade_shows_once() {
    run("a16", |db| async move {
        let mut su = db.su().await;
        let a = party(&mut su, "A").await;
        let silver = commodity(&mut su, "silver").await;
        let t = crate::fixture::trade(&mut su, a, silver, "sell", 10 * KG).await;
        deliver(&mut su, t, 3 * KG, Some(1)).await;
        deliver(&mut su, t, 3 * KG, Some(2)).await;
        for (do_id, d, resid) in [(1, -1000, 3 * KG), (2, -2000, 2 * KG)] {
            let u = sell(&mut su, a, silver, 5 * KG, 5 * KG, do_id).await;
            let members = vec![
                Member { trade: t, w: 10 * KG, d, resid },
                Member::new(u, 5 * KG),
            ];
            net(&mut su, &Net::new(do_id, a, silver, d, members)).await;
        }
        let mut app = db.app().await;
        assert_eq!(
            scalar(&mut app, "select count(*) from delivery_net where status = 'AWAIT_PICK'").await,
            2,
            "two live nets"
        );
        assert_eq!(
            scalar(&mut app, &format!("select (count(*) * 100000 + sum(pending))::bigint from trade_delivery_v where trade_id = {t}")).await,
            100_000 + KG,
            "one view row for T, pending 1 kg"
        );

        let rows = report(&db, a).await;
        let dated: Vec<&GroupRow> = rows.iter().filter(|r| !r.g_party && !r.g_commodity && !r.g_date).collect();
        assert_eq!(dated.len(), 1, "T in one date row, {rows:?}");
        assert_eq!((dated[0].booked, dated[0].delivered, dated[0].pending), (20 * KG, 16 * KG, 3000));
        let grand = rows.iter().find(|r| r.g_party && r.side == "sell").unwrap();
        assert_eq!(grand.booked, 20 * KG, "T, U1 and U2 booked once each");
    })
    .await;
}
