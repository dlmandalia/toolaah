//! Credits and the settle stamp: G-61-10 raw part (over-credit, non-member credit, the annex C view
//! executes with CASE), A8 (m1 raw INSERT of a later-status net, m2 concurrent credits and credit
//! status) and G-61-12 raw part (an over-stamp breaks `delivered + pending + short_closed = qty`).
//! Every credit and stamp runs as `toolaah_app`.

use std::time::Duration;

use sqlx::{Connection, PgConnection};

use crate::fixture::{
    KG, Member, Net, commodity, credit_sql, deliver, move_sql, net, party, sell, settle_sql,
    short_net,
};
use crate::harness::{TestDb, exec, expect_err, run, scalar};

/// Sum of `credit_e4` on `net`.
async fn credited(c: &mut PgConnection, net: i64) -> i64 {
    scalar(
        c,
        &format!("select coalesce(sum(credit_e4), 0)::bigint from delivery_net_credit where net_id = {net}"),
    )
    .await
}

/// A credit of 2000 then 1001 on a net short 3000: the second is `P0001 toolaah:net_immut`
/// (`trg_dnc_cap`). A credit naming a trade that is not a member: `23503` on the composite FK.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn g61_10_over_credit_and_non_member_credit() {
    run("g61_10_credit", |db| async move {
        let mut su = db.su().await;
        let a = party(&mut su, "A").await;
        let silver = commodity(&mut su, "silver").await;
        let (n, t) = short_net(&mut su, a, silver, 101, 3000).await;
        let outsider = sell(&mut su, a, silver, 5 * KG, 4 * KG, 101).await;
        let mut app = db.app().await;
        exec(&mut app, &credit_sql(n, t, 1, 2000)).await.unwrap();
        expect_err(
            exec(&mut app, &credit_sql(n, t, 2, 1001)).await,
            "P0001",
            "toolaah:net_immut",
        );
        expect_err(
            exec(&mut app, &credit_sql(n, outsider, 3, 500)).await,
            "23503",
            "delivery_net_credit_net_id_trade_id_fkey",
        );
        assert_eq!(credited(&mut su, n).await, 2000);
    })
    .await;
}

/// `delivery_net_alloc_v` executes as `toolaah_app` on a live net, and its definition carries the
/// `+1` as a CASE, never an `::int` cast (data §1 0217, R-2).
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn g61_10_alloc_view_executes_with_case() {
    run("g61_10_view", |db| async move {
        let mut su = db.su().await;
        let a = party(&mut su, "A").await;
        let silver = commodity(&mut su, "silver").await;
        let (n, _) = short_net(&mut su, a, silver, 101, 3000).await;
        let mut app = db.app().await;
        assert_eq!(
            scalar(
                &mut app,
                &format!(
                    "select sum(alloc_e4)::bigint from delivery_net_alloc_v where net_id = {n}"
                )
            )
            .await,
            3000
        );
        let def: String =
            sqlx::query_scalar("select pg_get_viewdef('delivery_net_alloc_v'::regclass, true)")
                .fetch_one(&mut app)
                .await
                .unwrap();
        assert!(def.contains("CASE"), "no CASE in {def}");
        assert!(!def.contains("::int"), "an ::int cast in {def}");
    })
    .await;
}

/// Raw INSERT of a net as FULFILLED, as SETTLED, as CARRIED, or in its starting status with a
/// `fix_*` value: `P0001 toolaah:net_immut` (`trg_dn_insert`); no net row.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn a8_insert_net_in_later_status() {
    run("a8_insert", |db| async move {
        let mut su = db.su().await;
        let a = party(&mut su, "A").await;
        let silver = commodity(&mut su, "silver").await;
        let insert = |status: &str, net_e4: i64, fix: &str| {
            format!(
                "insert into delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status, \
                 fix_mcx_p, fix_prem_p, fix_rate_p) values (101, {a}, 'sell', {silver}, {net_e4}, 1, {}, \
                 '{status}', {fix})",
                5 * KG
            )
        };
        let mut app = db.app().await;
        for sql in [
            insert("FULFILLED", -3000, "null, null, null"),
            insert("SETTLED", -3000, "9000000, 50000, 9050000"),
            insert("CARRIED", -3000, "null, null, null"),
            insert("AWAIT_PICK", -3000, "null, null, 9050000"),
            insert("AWAIT_FIX", 1000, "9000000, null, null"),
        ] {
            expect_err(exec(&mut app, &sql).await, "P0001", "toolaah:net_immut");
        }
        assert_eq!(scalar(&mut su, "select count(*) from delivery_net").await, 0);
    })
    .await;
}

/// Runs `begin; <credit>; commit` on its own `toolaah_app` login.
async fn credit_txn(mut c: PgConnection, sql: String) -> Result<(), sqlx::Error> {
    let mut tx = c.begin().await?;
    exec(&mut tx, &sql).await?;
    tx.commit().await
}

/// Waits until a `toolaah_app` backend waits on a lock (read on the owner login).
async fn until_lock_wait(su: &mut PgConnection) {
    for _ in 0..500 {
        let n = scalar(
            su,
            "select count(*) from pg_stat_activity where usename = 'toolaah_app' \
             and wait_event_type = 'Lock' and datname = current_database()",
        )
        .await;
        if n > 0 {
            return;
        }
        tokio::time::sleep_until(tokio::time::Instant::now() + Duration::from_millis(10)).await;
    }
    panic!("the second credit never waited on the net row lock");
}

/// Two raw credits of 1500 on two `toolaah_app` logins against a short of 2000: one commits and the
/// other fails `P0001 toolaah:net_immut`, never both. Once forced (the second waits on the first's
/// row lock, then sees its commit), then 20 free races on fresh nets; credits of 800 + 800 both fit.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn a8_concurrent_credits_never_exceed_cap() {
    run("a8_race", |db| async move {
        let mut su = db.su().await;
        let a = party(&mut su, "A").await;
        let silver = commodity(&mut su, "silver").await;

        // Forced interleave.
        let (n, t) = short_net(&mut su, a, silver, 100, 2000).await;
        let mut first = db.app().await;
        let mut tx = first.begin().await.unwrap();
        exec(&mut tx, &credit_sql(n, t, 1, 1500)).await.unwrap();
        let second = tokio::spawn(credit_txn(db.app().await, credit_sql(n, t, 2, 1500)));
        until_lock_wait(&mut su).await;
        tx.commit().await.unwrap();
        expect_err(second.await.unwrap(), "P0001", "toolaah:net_immut");
        assert_eq!(credited(&mut su, n).await, 1500, "forced interleave");

        // Free races.
        for i in 0..20 {
            let (n, t) = short_net(&mut su, a, silver, 200 + i, 2000).await;
            let (x, y) = tokio::join!(
                tokio::spawn(credit_txn(db.app().await, credit_sql(n, t, 1, 1500))),
                tokio::spawn(credit_txn(db.app().await, credit_sql(n, t, 2, 1500))),
            );
            let (x, y) = (x.unwrap(), y.unwrap());
            let lost = match (x, y) {
                (Ok(()), Err(e)) | (Err(e), Ok(())) => Err::<(), _>(e),
                other => panic!("race {i}: want exactly one commit, got {other:?}"),
            };
            expect_err(lost, "P0001", "toolaah:net_immut");
            assert_eq!(credited(&mut su, n).await, 1500, "race {i}");
        }

        // Both fit.
        let (n, t) = short_net(&mut su, a, silver, 300, 2000).await;
        let (x, y) = tokio::join!(
            tokio::spawn(credit_txn(db.app().await, credit_sql(n, t, 1, 800))),
            tokio::spawn(credit_txn(db.app().await, credit_sql(n, t, 2, 800))),
        );
        x.unwrap().unwrap();
        y.unwrap().unwrap();
        assert_eq!(credited(&mut su, n).await, 1600, "both fit");
    })
    .await;
}

/// A credit within the cap on a PD, ST, FU, EF or Z net: `P0001 toolaah:net_immut` (credit only on
/// AWAIT_PICK or CARRIED); no credit row.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn a8_credit_on_closed_status() {
    run("a8_status", |db| async move {
        let mut su = db.su().await;
        let a = party(&mut su, "A").await;
        let silver = commodity(&mut su, "silver").await;
        let (pd, pd_t) = short_net(&mut su, a, silver, 101, 3000).await;
        let (st, st_t) = short_net(&mut su, a, silver, 102, 3000).await;
        let (fu, fu_t) = short_net(&mut su, a, silver, 103, 3000).await;
        let ef_t = sell(&mut su, a, silver, 5 * KG, 5 * KG + 1000, 104).await;
        let ef = net(
            &mut su,
            &Net::new(
                104,
                a,
                silver,
                1000,
                vec![Member {
                    trade: ef_t,
                    w: 5 * KG,
                    d: 1000,
                    resid: 0,
                }],
            ),
        )
        .await;
        let z_t = sell(&mut su, a, silver, 5 * KG, 5 * KG, 105).await;
        let z = net(
            &mut su,
            &Net::new(105, a, silver, 0, vec![Member::new(z_t, 5 * KG)]),
        )
        .await;
        let mut app = db.app().await;
        exec(&mut app, &move_sql(pd, "PRICE_DIFF_AWAIT_FIX"))
            .await
            .unwrap();
        exec(&mut app, &move_sql(st, "PRICE_DIFF_AWAIT_FIX"))
            .await
            .unwrap();
        exec(&mut app, &settle_sql(st)).await.unwrap();
        exec(&mut app, &move_sql(fu, "FULFILLED")).await.unwrap();
        for (label, n, t) in [
            ("PD", pd, pd_t),
            ("ST", st, st_t),
            ("FU", fu, fu_t),
            ("EF", ef, ef_t),
            ("Z", z, z_t),
        ] {
            let res = exec(&mut app, &credit_sql(n, t, 1, 100)).await;
            expect_err(res, "P0001", "toolaah:net_immut");
            assert_eq!(credited(&mut su, n).await, 0, "{label}");
        }
    })
    .await;
}

/// The G-61-12 net on `party`: T1 qty 5 kg, 5.1 delivered (d +0.1, resid 0); T2 qty 5 kg, 4.7
/// delivered (d -0.3, resid 0.3); net -0.2. Then, as `toolaah_app`: a later 0.1 bar on T2 credited
/// to the net, SP > PD > ST. Returns T2.
async fn settled_after_credit(
    db: &TestDb,
    su: &mut PgConnection,
    party: i64,
    silver: i64,
    do_id: i64,
) -> i64 {
    let t1 = sell(su, party, silver, 5 * KG, 51_000, do_id).await;
    let t2 = sell(su, party, silver, 5 * KG, 47_000, do_id).await;
    let members = vec![
        Member {
            trade: t1,
            w: 5 * KG,
            d: 1000,
            resid: 0,
        },
        Member {
            trade: t2,
            w: 5 * KG,
            d: -3000,
            resid: 3000,
        },
    ];
    let n = net(su, &Net::new(do_id, party, silver, -2000, members)).await;
    deliver(su, t2, 1000, Some(do_id)).await;
    let mut app = db.app().await;
    exec(&mut app, &credit_sql(n, t2, 1, 1000)).await.unwrap();
    exec(&mut app, &move_sql(n, "PRICE_DIFF_AWAIT_FIX"))
        .await
        .unwrap();
    exec(&mut app, &settle_sql(n)).await.unwrap();
    t2
}

/// The CR-034 settle stamp statement (`STAMP_SQL`), restated with literals.
fn stamp_sql(trade: i64, qty: i64) -> String {
    format!(
        "update trade set closed_short_at = clock_timestamp(), short_closed_qty = {qty}, \
         version = version + 1 where id = {trade} and closed_short_at is null"
    )
}

/// Rows of `trade` that break the identity in `trade_delivery_v`. A stamped trade, or one in no net,
/// must read `delivered_qty + pending + short_closed_qty = qty`. An unstamped net member must read
/// `pending = greatest(qty - delivered_qty - short_closed_qty - resid_e4, 0)` (LLD api §7 / 0216,
/// ADR-032).
async fn identity_breaks(c: &mut PgConnection, trade: i64) -> i64 {
    scalar(
        c,
        &format!(
            "select count(*) from trade t join trade_delivery_v d on d.trade_id = t.id \
             left join (select trade_id, max(resid_e4) resid_e4 from delivery_net_trade \
             group by trade_id) nt on nt.trade_id = t.id \
             where t.id = {trade} and case \
             when t.closed_short_at is null and nt.trade_id is not null \
             then d.pending <> greatest(t.qty - d.delivered_qty - d.short_closed_qty - nt.resid_e4, 0) \
             else d.delivered_qty + d.pending + d.short_closed_qty <> t.qty end"
        ),
    )
    .await
}

/// Party A: the stamp `resid - credit` = 0.3 - 0.1 = 0.2 on T2 commits and the identity holds
/// (positive control). Party B, same fixture: the over-stamp 0.3 (resid, credit ignored) must be
/// rejected, so the identity still holds and T2 is not stamped. The LLD names no guard for it; the
/// identity after the attempt is the assertion (evidence/U3.32/defects.md D2).
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn g61_12_over_stamp_breaks_identity() {
    run("g61_12", |db| async move {
        let mut su = db.su().await;
        let a = party(&mut su, "A").await;
        let b = party(&mut su, "B").await;
        let silver = commodity(&mut su, "silver").await;
        let ok = settled_after_credit(&db, &mut su, a, silver, 101).await;
        let over = settled_after_credit(&db, &mut su, b, silver, 102).await;
        let mut app = db.app().await;

        exec(&mut app, &stamp_sql(ok, 2000)).await.unwrap();
        assert_eq!(
            identity_breaks(&mut app, ok).await,
            0,
            "stamp resid - credit"
        );

        let res = exec(&mut app, &stamp_sql(over, 3000)).await;
        let breaks = identity_breaks(&mut app, over).await;
        let stamped = scalar(
            &mut app,
            &format!(
                "select count(*) from trade where id = {over} and closed_short_at is not null"
            ),
        )
        .await;
        assert_eq!(
            (breaks, stamped),
            (0, 0),
            "over-stamp 0.3 on a 0.2 short must be rejected; the statement returned {res:?}"
        );
    })
    .await;
}
