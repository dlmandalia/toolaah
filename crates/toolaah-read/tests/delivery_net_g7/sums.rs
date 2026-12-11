//! G-61-13 / A4 (M5, `trg_dn_sums` deferred to COMMIT) and A19 (R-7 CHECKs on `net_e4` and
//! `fix_rate_p`), as `toolaah_app`.

use sqlx::Connection;

use crate::fixture::{KG, Member, Net, commodity, members_sql, net_sql, party, sells, try_net};
use crate::harness::{exec, expect_err, run, scalar};

/// A net with 0 members, a wrong parent `w_e4`, `petis` or `net_e4` (the `d_e4` sum), or 129
/// members: the INSERTs succeed and COMMIT fails with `P0001 toolaah:net_sums`. 128 members commit.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn g61_13_a4_net_sums_at_commit() {
    run("g61_13", |db| async move {
        let mut su = db.su().await;
        let a = party(&mut su, "A").await;
        let silver = commodity(&mut su, "silver").await;
        let one = sells(&mut su, a, silver, 101, 1).await;
        let many = sells(&mut su, a, silver, 102, 129).await;
        let m = |t: i64| Member::new(t, 5 * KG);
        let short = Member {
            trade: one[0],
            w: 5 * KG,
            d: -2999,
            resid: 2999,
        };
        let cases = [
            (
                "0 members",
                Net {
                    w: Some(5 * KG),
                    petis: Some(1),
                    ..Net::new(101, a, silver, 0, vec![])
                },
            ),
            (
                "wrong w_e4",
                Net {
                    w: Some(5 * KG + 1),
                    ..Net::new(101, a, silver, 0, vec![m(one[0])])
                },
            ),
            (
                "wrong petis",
                Net {
                    petis: Some(2),
                    ..Net::new(101, a, silver, 0, vec![m(one[0])])
                },
            ),
            (
                "wrong d_e4 sum",
                Net::new(101, a, silver, -3000, vec![short]),
            ),
            (
                "K = 129",
                Net::new(102, a, silver, 0, many.iter().map(|&t| m(t)).collect()),
            ),
        ];
        let mut app = db.app().await;
        for (label, n) in &cases {
            let mut tx = app.begin().await.unwrap();
            let id: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(net_sql(n)))
                .fetch_one(&mut *tx)
                .await
                .unwrap_or_else(|e| panic!("{label}: net INSERT: {e}"));
            if !n.members.is_empty() {
                exec(&mut tx, &members_sql(id, &n.members))
                    .await
                    .unwrap_or_else(|e| panic!("{label}: member INSERT: {e}"));
            }
            expect_err(tx.commit().await, "P0001", "toolaah:net_sums");
            assert_eq!(
                scalar(&mut su, "select count(*) from delivery_net").await,
                0,
                "{label}"
            );
        }
        let k128 = Net::new(
            102,
            a,
            silver,
            0,
            many[..128].iter().map(|&t| m(t)).collect(),
        );
        let id = try_net(&mut app, &k128).await.unwrap();
        assert_eq!(
            scalar(
                &mut su,
                &format!("select count(*) from delivery_net_trade where net_id = {id}")
            )
            .await,
            128
        );
    })
    .await;
}

/// `net_e4 = 1e9 + 1` fails `23514 delivery_net_net_e4_check`; `net_e4 = 1e9` commits.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn a19_net_e4_cap() {
    run("a19_net_e4", |db| async move {
        let mut su = db.su().await;
        let a = party(&mut su, "A").await;
        let silver = commodity(&mut su, "silver").await;
        let t = sells(&mut su, a, silver, 101, 1).await[0];
        let extra = |e: i64| {
            Net::new(
                101,
                a,
                silver,
                e,
                vec![Member {
                    trade: t,
                    w: 5 * KG,
                    d: e,
                    resid: 0,
                }],
            )
        };
        let mut app = db.app().await;
        expect_err(
            try_net(&mut app, &extra(1_000_000_001)).await,
            "23514",
            "delivery_net_net_e4_check",
        );
        assert_eq!(
            scalar(&mut su, "select count(*) from delivery_net").await,
            0
        );
        try_net(&mut app, &extra(1_000_000_000)).await.unwrap();
        assert_eq!(
            scalar(
                &mut su,
                "select count(*) from delivery_net where net_e4 = 1000000000"
            )
            .await,
            1
        );
    })
    .await;
}

/// The EF > EB fix stamp with `fix_rate_p` 0 or `1e9 + 1` fails `23514
/// delivery_net_fix_rate_p_check` and leaves the net AWAIT_FIX; 1 and `1e9` commit.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn a19_fix_rate_p_range() {
    run("a19_fix_rate", |db| async move {
        let mut su = db.su().await;
        let a = party(&mut su, "A").await;
        let silver = commodity(&mut su, "silver").await;
        let mut nets = Vec::new();
        for do_id in [101, 102, 103] {
            let t = sells(&mut su, a, silver, do_id, 1).await[0];
            let m = Member {
                trade: t,
                w: 5 * KG,
                d: 1000,
                resid: 0,
            };
            nets.push(
                crate::fixture::net(&mut su, &Net::new(do_id, a, silver, 1000, vec![m])).await,
            );
        }
        let stamp = |n: i64, rate: i64| {
            format!(
                "update delivery_net set status = 'EXTRA_BILLED', fix_mcx_p = 1, fix_prem_p = 0, \
                 fix_rate_p = {rate} where id = {n}"
            )
        };
        let mut app = db.app().await;
        for rate in [0, 1_000_000_001] {
            expect_err(
                exec(&mut app, &stamp(nets[0], rate)).await,
                "23514",
                "delivery_net_fix_rate_p_check",
            );
        }
        assert_eq!(crate::fixture::status(&mut su, nets[0]).await, "AWAIT_FIX");
        exec(&mut app, &stamp(nets[1], 1)).await.unwrap();
        exec(&mut app, &stamp(nets[2], 1_000_000_000))
            .await
            .unwrap();
        assert_eq!(
            scalar(
                &mut su,
                "select count(*) from delivery_net where status = 'EXTRA_BILLED'"
            )
            .await,
            2
        );
    })
    .await;
}
