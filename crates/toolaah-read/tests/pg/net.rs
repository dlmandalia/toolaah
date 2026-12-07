//! CR-062: the netted term and the net short rows of `REPORT_SQL` (04-lld/12-delta-v061-api.md §7;
//! 0216, 0217). Live-net members count `booked` and `delivered` as usual, `pending` only as their
//! `delivery_net_alloc_v` share, and the rest of their short as `netted`; every row keeps
//! `booked - delivered - netted = pending`.

use sqlx::PgPool;
use toolaah_read::pending_delivery::{GroupRow, REPORT_SQL, ReportStore, ReportTx};
use toolaah_read::pg::PgReportStore;

use crate::support::{
    Member, NewTrade, commodity, row, seed_do_delivery, seed_net, seed_party, seed_report,
    seed_trade, test_db,
};

const LEAF: (bool, bool, bool) = (false, false, false);
const LINE: (bool, bool, bool) = (false, true, false);
const SECTION: (bool, bool, bool) = (false, true, true);
const GRAND: (bool, bool, bool) = (true, true, true);

/// One peti of silver, 1e-4 kg (the members' equal `w_e4`).
const PETI: i64 = 300_000;

/// `r` with `netted` set.
fn netted(mut r: GroupRow, n: i64) -> GroupRow {
    r.netted = n;
    r
}

/// G-61-2: the working line holds exactly on every row.
fn assert_identity(rows: &[GroupRow]) {
    assert!(!rows.is_empty());
    for r in rows {
        assert_eq!(
            r.booked - r.delivered - r.netted,
            r.pending,
            "identity on {r:?}"
        );
    }
}

/// `report_rows(party)` in one report transaction.
async fn report(pool: &PgPool, party: Option<i64>) -> Vec<GroupRow> {
    let store = PgReportStore::new(pool.clone());
    let mut tx = store.begin().await.unwrap();
    let rows = tx.report_rows(party).await.unwrap();
    tx.commit().await.unwrap();
    rows
}

/// A non-void regular sell trade.
async fn sell(
    pool: &PgPool,
    party: i64,
    commodity: i64,
    qty: i64,
    promised: Option<&str>,
    serial: i32,
) -> i64 {
    seed_trade(
        pool,
        NewTrade {
            party,
            side: "sell",
            trade_type: "regular",
            commodity,
            qty,
            promised,
            serial,
            reference: &format!("N-{serial}"),
            void: false,
        },
    )
    .await
}

#[derive(Clone, Copy, Debug)]
struct Golden {
    a: i64,
    silver: i64,
    t1: i64,
    t2: i64,
}

/// HLD §7 golden (G-61-7): party A sells T1 (5 kg for 2026-12-10, 5.1 delivered) and T2 (5 kg, no
/// date, 4.7 delivered) on DO 1, netted in one `AWAIT_PICK` net of -0.2 kg with equal `w_e4`.
async fn seed_golden(pool: &PgPool) -> Golden {
    let a = seed_party(pool, "A").await;
    let silver = commodity(pool, "silver").await;
    let t1 = sell(pool, a, silver, 50_000, Some("2026-12-10"), 11).await;
    let t2 = sell(pool, a, silver, 50_000, None, 12).await;
    seed_do_delivery(pool, t1, silver, 51_000, 1).await;
    seed_do_delivery(pool, t2, silver, 47_000, 1).await;
    seed_net(
        pool,
        1,
        a,
        silver,
        &[
            Member {
                trade: t1,
                w_e4: PETI,
                d_e4: 1_000,
                resid_e4: 0,
            },
            Member {
                trade: t2,
                w_e4: PETI,
                d_e4: -3_000,
                resid_e4: 3_000,
            },
        ],
    )
    .await;
    Golden { a, silver, t1, t2 }
}

/// The golden's rows for party A, then its grand sell row.
fn golden_rows(g: Golden) -> Vec<GroupRow> {
    let (a, silver) = (Some(g.a), Some(g.silver));
    let total = [100_000, 97_000, 2_000, 0];
    vec![
        netted(
            row(
                LEAF,
                a,
                "sell",
                silver,
                Some("2026-12-10"),
                [50_000, 50_000, 1_000, 0],
                false,
            ),
            -1_000,
        ),
        netted(
            row(
                LEAF,
                a,
                "sell",
                silver,
                None,
                [50_000, 47_000, 1_000, 0],
                false,
            ),
            2_000,
        ),
        netted(row(LINE, a, "sell", silver, None, total, false), 1_000),
        netted(row(SECTION, a, "sell", None, None, total, false), 1_000),
        netted(row(GRAND, None, "sell", None, None, total, false), 1_000),
    ]
}

/// AC 1-3: the golden working line `10 - 9.7 - 0.1 = 0.2`, members read 0 in the view, and each
/// leaf row is the member's alloc share only.
#[tokio::test]
async fn pg_net_golden_working_line_and_alloc_rows() {
    let Some(db) = test_db("net_golden").await else {
        return;
    };
    let g = seed_golden(&db.pool).await;

    let rows = report(&db.pool, None).await;
    assert_identity(&rows);
    assert_eq!(rows, golden_rows(g));

    for t in [g.t1, g.t2] {
        let view: i64 =
            sqlx::query_scalar("SELECT pending FROM trade_delivery_v WHERE trade_id = $1")
                .bind(t)
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(view, 0, "member {t} reads pending 0 in trade_delivery_v");
        let alloc: Vec<i64> =
            sqlx::query_scalar("SELECT alloc_e4 FROM delivery_net_alloc_v WHERE trade_id = $1")
                .bind(t)
                .fetch_all(&db.pool)
                .await
                .unwrap();
        assert_eq!(alloc, vec![1_000], "member {t} alloc share");
    }
    let leaves: Vec<(Option<&str>, i64)> = rows
        .iter()
        .filter(|r| !r.g_date)
        .map(|r| (r.promised_date.as_deref(), r.pending))
        .collect();
    assert_eq!(leaves, [(Some("2026-12-10"), 1_000), (None, 1_000)]);

    db.drop_schema().await;
}

/// AC 11: `report_rows(Some(A))` gives A's golden rows, and the grand row counts A only.
#[tokio::test]
async fn pg_net_party_filter() {
    let Some(db) = test_db("net_party").await else {
        return;
    };
    let g = seed_golden(&db.pool).await;
    let b = seed_party(&db.pool, "B").await;
    sell(&db.pool, b, g.silver, 20_000, Some("2026-12-11"), 21).await;

    let all = report(&db.pool, None).await;
    let only_a = report(&db.pool, Some(g.a)).await;
    assert_identity(&all);
    assert_identity(&only_a);

    let want = golden_rows(g);
    assert_eq!(only_a, want);
    let a_rows: Vec<GroupRow> = all
        .iter()
        .filter(|r| r.party_id == Some(g.a))
        .cloned()
        .collect();
    assert_eq!(a_rows, want[..4]);
    let grand_all = all.iter().find(|r| r.g_party).unwrap();
    assert_eq!(
        (
            grand_all.booked,
            grand_all.delivered,
            grand_all.netted,
            grand_all.pending
        ),
        (120_000, 97_000, 1_000, 22_000)
    );

    db.drop_schema().await;
}

/// AC 4: trades in no net read the same before and after an unrelated live net, with `netted` 0.
#[tokio::test]
async fn pg_net_non_members_unchanged() {
    let Some(db) = test_db("net_non_members").await else {
        return;
    };
    let s = seed_report(&db.pool).await;
    let before = report(&db.pool, None).await;
    assert_identity(&before);
    assert!(before.iter().all(|r| r.netted == 0), "{before:?}");

    let c = seed_party(&db.pool, "C").await;
    let t = sell(&db.pool, c, s.silver, 50_000, None, 31).await;
    seed_do_delivery(&db.pool, t, s.silver, 48_000, 7).await;
    seed_net(
        &db.pool,
        7,
        c,
        s.silver,
        &[Member {
            trade: t,
            w_e4: PETI,
            d_e4: -2_000,
            resid_e4: 2_000,
        }],
    )
    .await;
    let after = report(&db.pool, None).await;
    assert_identity(&after);

    let parties = |rows: &[GroupRow]| -> Vec<GroupRow> {
        rows.iter()
            .filter(|r| r.party_id == Some(s.a) || r.party_id == Some(s.b))
            .cloned()
            .collect()
    };
    let (was, now) = (parties(&before), parties(&after));
    assert_eq!(was.len(), 10);
    assert_eq!(now, was);
    assert!(now.iter().all(|r| r.netted == 0));
    // The net's own party: alloc share 0.2 pending, nothing netted (its whole short is open).
    let line = after
        .iter()
        .find(|r| r.party_id == Some(c) && r.g_date && !r.g_commodity)
        .unwrap();
    assert_eq!(
        (line.booked, line.delivered, line.netted, line.pending),
        (50_000, 48_000, 0, 2_000)
    );

    db.drop_schema().await;
}

/// AC 5: members of a `NET_ZERO` net count as non-members. Party A (T6 `resid_e4` 1000) shows T6
/// only; party B (T8 `resid_e4` 2000) shows nothing.
#[tokio::test]
async fn pg_net_no_longer_live_members_are_non_members() {
    let Some(db) = test_db("net_not_live").await else {
        return;
    };
    let a = seed_party(&db.pool, "A").await;
    let b = seed_party(&db.pool, "B").await;
    let silver = commodity(&db.pool, "silver").await;
    for (party, do_id, resid, serial) in [(a, 5, 1_000, 51), (b, 6, 2_000, 61)] {
        let over = sell(&db.pool, party, silver, 50_000, Some("2026-12-10"), serial).await;
        let short = sell(&db.pool, party, silver, 50_000, None, serial + 1).await;
        seed_do_delivery(&db.pool, over, silver, 52_000, do_id).await;
        seed_do_delivery(&db.pool, short, silver, 48_000, do_id).await;
        seed_net(
            &db.pool,
            do_id,
            party,
            silver,
            &[
                Member {
                    trade: over,
                    w_e4: PETI,
                    d_e4: 2_000,
                    resid_e4: 0,
                },
                Member {
                    trade: short,
                    w_e4: PETI,
                    d_e4: -2_000,
                    resid_e4: resid,
                },
            ],
        )
        .await;
    }
    let status: Vec<String> = sqlx::query_scalar("SELECT status FROM delivery_net ORDER BY id")
        .fetch_all(&db.pool)
        .await
        .unwrap();
    assert_eq!(status, ["NET_ZERO", "NET_ZERO"]);

    let rows = report(&db.pool, None).await;
    assert_identity(&rows);
    let t6 = [50_000, 48_000, 1_000, 0];
    let (a_, silver_) = (Some(a), Some(silver));
    assert_eq!(
        rows,
        vec![
            netted(row(LEAF, a_, "sell", silver_, None, t6, false), 1_000),
            netted(row(LINE, a_, "sell", silver_, None, t6, false), 1_000),
            netted(row(SECTION, a_, "sell", None, None, t6, false), 1_000),
            netted(row(GRAND, None, "sell", None, None, t6, false), 1_000),
        ]
    );

    db.drop_schema().await;
}

/// `EXPLAIN (FORMAT JSON)` of `sql` with `$1` null, through a plpgsql helper so the JSON is
/// queried in SQL: whether a node scans `delivery_net_trade`, and how many nodes scanning a
/// `delivery_net*` table sit at or under a `SubPlan`.
async fn plan_shape(pool: &PgPool, sql: &str) -> (bool, i64) {
    sqlx::raw_sql(
        "CREATE OR REPLACE FUNCTION cr062_plan(q text) RETURNS jsonb LANGUAGE plpgsql AS $f$ \
         DECLARE j json; \
         BEGIN EXECUTE 'EXPLAIN (FORMAT JSON) ' || q INTO j USING NULL::bigint; RETURN j::jsonb; END \
         $f$",
    )
    .execute(pool)
    .await
    .unwrap();
    sqlx::query_as(
        "SELECT jsonb_path_exists(p, 'lax $.** ? (@.\"Relation Name\" == \"delivery_net_trade\")'), \
         (SELECT count(*) FROM jsonb_path_query(p, \
           'lax $.** ? (@.\"Parent Relationship\" == \"SubPlan\").** ? (@.\"Relation Name\" starts with \"delivery_net\")')) \
         FROM cr062_plan($1) p",
    )
    .bind(sql)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// AC 9 (G-61-1): membership and alloc shares are joined per `trade_id`; no per-trade subplan
/// scans a net table. The probe is checked against a correlated `EXISTS` first.
#[tokio::test]
async fn pg_net_plan_has_no_per_trade_subplan() {
    let Some(db) = test_db("net_plan").await else {
        return;
    };
    seed_golden(&db.pool).await;

    let correlated = "select t.id, exists (select 1 from delivery_net_trade m where m.trade_id = t.id) \
                      from trade t where $1::bigint is null";
    let (_, under) = plan_shape(&db.pool, correlated).await;
    assert!(under > 0, "the probe sees a correlated subplan");

    let (scans, under) = plan_shape(&db.pool, REPORT_SQL).await;
    assert!(scans, "the report plan scans delivery_net_trade");
    assert_eq!(under, 0, "no delivery_net* scan under a SubPlan");

    db.drop_schema().await;
}
