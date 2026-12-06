//! G-61-2: the remainder property of `delivery_net_alloc_v` (data §1 0217). For random (P, w[])
//! with K from 1 to 128, equal and unequal weights, at the caps (W <= 1e9, P <= W, so P * w <=
//! 1e18): every live net's rows sum to P, every `alloc_e4` is >= 0, the +1 units go by (r DESC,
//! trade_id ASC), the rows equal an i128 reference (floor of P * w / W, then +1 by that order), and
//! a rerun returns the same rows. W = 0 and a negative P are rejected.
//!
//! Two ways in, both read as `toolaah_app`:
//! - real nets seeded as the owner (trades, RELEASED peti allocations on the DO, members, credits),
//!   read through the view itself;
//! - bulk cases through the view's own definition (`pg_get_viewdef`), run over session temp tables
//!   named `delivery_net`, `delivery_net_trade`, `delivery_net_credit` and `trade`, which shadow the
//!   real tables (`pg_temp` is searched first). Seeding 10^6 real nets of up to 128 members each is
//!   not a test-sized fixture; the SQL text evaluated is the view's, unchanged.
//!
//! The PRNG is splitmix64 with the fixed [`SEED`]; no crate is added.

use std::collections::BTreeMap;

use sqlx::PgConnection;

use crate::fixture::{KG, Member, Net, commodity, credit_sql, net, party, sells, try_net};
use crate::harness::{exec, expect_err, run, scalar};

/// The fixed seed of every G-61-2 run.
pub const SEED: u64 = 0x6061_0002_5eed_0001;
/// Cases in `g61_2_remainder_property` (README).
const DEFAULT_CASES: usize = 10_000;
/// Cases in `g61_2_remainder_full_1e6` (the LLD figure).
const FULL_CASES: usize = 1_000_000;
/// Cases per round trip in the bulk run.
const BATCH: usize = 10_000;
/// R-7 cap: `w_e4 <= 1e9` on the parent, so W and P are at most 1e9.
const CAP: i64 = 1_000_000_000;
/// Trade ids the bulk cases draw their members from.
const TRADES: i64 = 1000;
/// The live statuses (ix_dn_live).
const LIVE: [&str; 3] = ["AWAIT_PICK", "CARRIED", "PRICE_DIFF_AWAIT_FIX"];

/// splitmix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform in `lo..=hi`.
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % (hi - lo + 1) as u64) as i64
    }
}

/// One (P, w[]) case: `credit` is already taken off, so the net is short `p + credit`.
#[derive(Clone, Debug)]
struct Case {
    p: i64,
    credit: i64,
    w: Vec<i64>,
}

impl Case {
    fn net_e4(&self) -> i64 {
        -(self.p + self.credit)
    }
}

/// A case with `k` members. Weights: equal, equal at the cap, unequal, or one heavy member and the
/// rest 1. P: W, 1, or uniform in 1..=W; P = 0 only when `allow_zero`. A quarter of the cases
/// carry a credit, never past `W - P` (`-net_e4 <= w_e4`).
fn case(rng: &mut Rng, k: usize, allow_zero: bool) -> Case {
    let per = CAP / k as i64;
    let w: Vec<i64> = match rng.range(0, 3) {
        0 => vec![rng.range(1, per); k],
        1 => vec![per; k],
        2 => (0..k).map(|_| rng.range(1, per)).collect(),
        _ => (0..k)
            .map(|i| if i == 0 { rng.range(1, per) } else { 1 })
            .collect(),
    };
    let total: i64 = w.iter().sum();
    let p = match rng.range(0, 4) {
        0 | 1 => total,
        2 => 1,
        3 if allow_zero => rng.range(0, total),
        _ => rng.range(1, total),
    };
    let credit = if rng.range(0, 3) == 0 {
        rng.range(0, total - p)
    } else {
        0
    };
    Case { p, credit, w }
}

/// K: 1 and 128 an eighth of the time each, else uniform in 1..=128.
fn k(rng: &mut Rng) -> usize {
    match rng.range(0, 7) {
        0 => 1,
        1 => 128,
        _ => rng.range(1, 128) as usize,
    }
}

/// The cap cases every run starts with: P * w = 1e18 at K = 1; K = 128 equal at the cap with P =
/// W; K = 128 unequal with P = 1 and P = W - 1.
fn cap_cases() -> Vec<Case> {
    let per = CAP / 128;
    let unequal: Vec<i64> = (1..=128).map(|i| per - i).collect();
    let w: i64 = unequal.iter().sum();
    vec![
        Case {
            p: CAP,
            credit: 0,
            w: vec![CAP],
        },
        Case {
            p: per * 128,
            credit: 0,
            w: vec![per; 128],
        },
        Case {
            p: 1,
            credit: 0,
            w: unequal.clone(),
        },
        Case {
            p: w - 1,
            credit: 1,
            w: unequal,
        },
    ]
}

/// The i128 reference: `floor(P * w / W)`, then +1 for the first `P - sum(floor)` members by
/// (r DESC, trade_id ASC). Rows with alloc > 0, by trade id.
fn reference(p: i64, members: &[(i64, i64)]) -> Vec<(i64, i64)> {
    let total: i128 = members.iter().map(|&(_, w)| w as i128).sum();
    let mut split: Vec<(i64, i128, i128)> = members
        .iter()
        .map(|&(t, w)| {
            (
                t,
                p as i128 * w as i128 / total,
                p as i128 * w as i128 % total,
            )
        })
        .collect();
    let rem = p as i128 - split.iter().map(|s| s.1).sum::<i128>();
    split.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
    for s in split.iter_mut().take(rem as usize) {
        s.1 += 1;
    }
    let mut rows: Vec<(i64, i64)> = split
        .into_iter()
        .filter(|s| s.1 > 0)
        .map(|s| (s.0, i64::try_from(s.1).unwrap()))
        .collect();
    rows.sort();
    rows
}

/// Net id to (P, `(trade_id, w_e4)` members).
type Expected = BTreeMap<i64, (i64, Vec<(i64, i64)>)>;

/// Asserts the rows of every net: sum = P, alloc >= 0, equal to the reference.
fn check(rows: &[(i64, i64, i64)], expected: &Expected) {
    let mut got: BTreeMap<i64, Vec<(i64, i64)>> = BTreeMap::new();
    for &(n, t, a) in rows {
        assert!(a >= 0, "net {n} trade {t}: alloc_e4 {a} < 0");
        got.entry(n).or_default().push((t, a));
    }
    for (n, (p, members)) in expected {
        let g = got.remove(n).unwrap_or_default();
        let sum: i64 = g.iter().map(|r| r.1).sum();
        assert_eq!(sum, *p, "net {n}: SUM(alloc_e4) <> P; members {members:?}");
        assert_eq!(
            g,
            reference(*p, members),
            "net {n}: rows differ from the reference (P {p}, members {members:?})"
        );
    }
    assert!(got.is_empty(), "rows for nets that are not live: {got:?}");
}

/// `(net_id, trade_id, alloc_e4)` of `sql`, ordered.
async fn alloc_rows(c: &mut PgConnection, sql: &str) -> Vec<(i64, i64, i64)> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "select net_id, trade_id, alloc_e4 from ({sql}) v order by net_id, trade_id"
    )))
    .fetch_all(c)
    .await
    .unwrap()
}

/// Runs `cases` through the view definition over shadow temp tables on `app`, `BATCH` at a time,
/// twice per batch.
async fn bulk(app: &mut PgConnection, rng: &mut Rng, cases: usize) {
    let def: String =
        sqlx::query_scalar("select pg_get_viewdef('delivery_net_alloc_v'::regclass, true)")
            .fetch_one(&mut *app)
            .await
            .unwrap();
    let def = def.trim().trim_end_matches(';').to_owned();
    exec(
        app,
        &format!(
            "create temp table delivery_net (id bigint primary key, net_e4 bigint not null, status text not null); \
             create temp table delivery_net_trade (net_id bigint not null, trade_id bigint not null, w_e4 bigint not null, \
             primary key (net_id, trade_id)); \
             create temp table delivery_net_credit (net_id bigint not null, credit_e4 bigint not null); \
             create temp table trade (id bigint primary key, void boolean not null); \
             insert into trade select g, false from generate_series(1, {TRADES}) g"
        ),
    )
    .await
    .unwrap();
    let mut fixed = cap_cases().into_iter();
    let mut pool: Vec<i64> = (1..=TRADES).collect();
    let mut done = 0;
    while done < cases {
        let n = BATCH.min(cases - done);
        let mut expected = BTreeMap::new();
        let (mut ids, mut nets, mut statuses) = (Vec::new(), Vec::new(), Vec::new());
        let (mut m_net, mut m_trade, mut m_w) = (Vec::new(), Vec::new(), Vec::new());
        let (mut c_net, mut c_e4) = (Vec::new(), Vec::new());
        for i in 0..n {
            let c = match fixed.next() {
                Some(c) => c,
                None => {
                    let k = k(rng);
                    case(rng, k, true)
                }
            };
            let id = i as i64 + 1;
            // Distinct member trade ids: a partial Fisher-Yates over the running permutation.
            let mut members = Vec::with_capacity(c.w.len());
            for (j, &w) in c.w.iter().enumerate() {
                let pick = rng.range(j as i64, TRADES - 1) as usize;
                pool.swap(j, pick);
                members.push((pool[j], w));
                m_net.push(id);
                m_trade.push(pool[j]);
                m_w.push(w);
            }
            ids.push(id);
            nets.push(c.net_e4());
            statuses.push(LIVE[rng.range(0, 2) as usize].to_owned());
            // Two credit rows when it splits, so the view's SUM is exercised.
            if c.credit > 0 {
                let half = c.credit / 2;
                for e4 in [half, c.credit - half] {
                    if e4 > 0 {
                        c_net.push(id);
                        c_e4.push(e4);
                    }
                }
            }
            expected.insert(id, (c.p, members));
        }
        exec(
            app,
            "truncate delivery_net, delivery_net_trade, delivery_net_credit",
        )
        .await
        .unwrap();
        sqlx::query(
            "insert into delivery_net select * from unnest($1::bigint[], $2::bigint[], $3::text[])",
        )
        .bind(&ids)
        .bind(&nets)
        .bind(&statuses)
        .execute(&mut *app)
        .await
        .unwrap();
        sqlx::query("insert into delivery_net_trade select * from unnest($1::bigint[], $2::bigint[], $3::bigint[])")
            .bind(&m_net)
            .bind(&m_trade)
            .bind(&m_w)
            .execute(&mut *app)
            .await
            .unwrap();
        sqlx::query(
            "insert into delivery_net_credit select * from unnest($1::bigint[], $2::bigint[])",
        )
        .bind(&c_net)
        .bind(&c_e4)
        .execute(&mut *app)
        .await
        .unwrap();
        let rows = alloc_rows(app, &def).await;
        check(&rows, &expected);
        assert_eq!(
            alloc_rows(app, &def).await,
            rows,
            "rerun of batch at case {done}"
        );
        done += n;
    }
}

/// Real nets through `delivery_net_alloc_v`: the cap cases at K = 1 and 128, then K = 1, 2, 3, 5,
/// 16, 127 and 128 with random weights and P (P >= 1, some with credits), in live statuses.
async fn real_nets(db: &crate::harness::TestDb, rng: &mut Rng) {
    let mut su = db.su().await;
    let a = party(&mut su, "A").await;
    let silver = commodity(&mut su, "silver").await;
    let mut cases = cap_cases();
    for k in [1, 2, 3, 5, 16, 127, 128] {
        cases.push(case(rng, k, false));
    }
    let mut expected = BTreeMap::new();
    for (i, c) in cases.iter().enumerate() {
        let do_id = 1000 + i as i64;
        let trades = sells(&mut su, a, silver, do_id, c.w.len()).await;
        let mut members: Vec<Member> = trades
            .iter()
            .zip(&c.w)
            .map(|(&t, &w)| Member::new(t, w))
            .collect();
        members[0].d = c.net_e4();
        let n = net(&mut su, &Net::new(do_id, a, silver, c.net_e4(), members)).await;
        if c.credit > 0 {
            exec(&mut su, &credit_sql(n, trades[0], 1, c.credit))
                .await
                .unwrap();
        }
        let status = LIVE[i % 3];
        if status != "AWAIT_PICK" {
            exec(
                &mut su,
                &format!("update delivery_net set status = '{status}' where id = {n}"),
            )
            .await
            .unwrap();
        }
        expected.insert(
            n,
            (c.p, trades.into_iter().zip(c.w.iter().copied()).collect()),
        );
    }
    let mut app = db.app().await;
    let rows = alloc_rows(&mut app, "select * from delivery_net_alloc_v").await;
    check(&rows, &expected);
    assert_eq!(
        alloc_rows(&mut app, "select * from delivery_net_alloc_v").await,
        rows,
        "rerun"
    );
}

/// G-61-2 default run: 11 real nets through the view, then [`DEFAULT_CASES`] bulk cases (the four
/// cap cases first) through its definition.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn g61_2_remainder_property() {
    run("g61_2", |db| async move {
        let mut rng = Rng(SEED);
        real_nets(&db, &mut rng).await;
        bulk(&mut db.app().await, &mut rng, DEFAULT_CASES).await;
        println!(
            "g61_2_remainder_property: 11 real nets + {DEFAULT_CASES} cases, seed {SEED:#018x}"
        );
    })
    .await;
}

/// G-61-2 full run: 10^6 bulk cases (the four cap cases first). Excluded from the standard run with
/// `--skip g61_2_remainder_full`; evidence runs it on its own.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn g61_2_remainder_full_1e6() {
    run("g61_2_full", |db| async move {
        let mut rng = Rng(SEED);
        bulk(&mut db.app().await, &mut rng, FULL_CASES).await;
        println!("g61_2_remainder_full_1e6: {FULL_CASES} cases, seed {SEED:#018x}");
    })
    .await;
}

/// W = 0 on the net (`23514 delivery_net_w_e4_check`) and on a member (`23514
/// delivery_net_trade_w_e4_check`). A negative P: a live net with `net_e4 > 0` is `P0001
/// toolaah:net_immut` (`trg_dn_insert` runs before the CHECK `delivery_net_extra_check`, which is
/// present under it), and a credit past the short is `P0001 toolaah:net_immut` (`trg_dnc_cap`).
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn g61_2_zero_w_and_negative_p_rejected() {
    run("g61_2_reject", |db| async move {
        let mut su = db.su().await;
        let a = party(&mut su, "A").await;
        let silver = commodity(&mut su, "silver").await;
        let t = sells(&mut su, a, silver, 101, 1).await[0];
        let mut app = db.app().await;
        let zero = Net { w: Some(0), ..Net::new(101, a, silver, 0, vec![Member::new(t, 5 * KG)]) };
        expect_err(try_net(&mut app, &zero).await, "23514", "delivery_net_w_e4_check");
        let zero_member = Net { w: Some(5 * KG), ..Net::new(101, a, silver, 0, vec![Member::new(t, 0)]) };
        expect_err(try_net(&mut app, &zero_member).await, "23514", "delivery_net_trade_w_e4_check");
        let live_extra = format!(
            "insert into delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status) \
             values (101, {a}, 'sell', {silver}, 1000, 1, {}, 'AWAIT_PICK')",
            5 * KG
        );
        expect_err(exec(&mut app, &live_extra).await, "P0001", "toolaah:net_immut");
        assert_eq!(scalar(&mut su, "select count(*) from delivery_net").await, 0);
        assert_eq!(
            scalar(
                &mut su,
                "select count(*) from pg_constraint where conrelid = 'delivery_net'::regclass \
                 and conname = 'delivery_net_extra_check' and contype = 'c' and convalidated",
            )
            .await,
            1
        );

        let n = try_net(
            &mut app,
            &Net::new(
                101,
                a,
                silver,
                -3000,
                vec![Member { trade: t, w: 5 * KG, d: -3000, resid: 3000 }],
            ),
        )
        .await
        .unwrap();
        expect_err(exec(&mut app, &credit_sql(n, t, 1, 3001)).await, "P0001", "toolaah:net_immut");
        assert_eq!(
            scalar(&mut app, &format!("select count(*) from delivery_net_alloc_v where net_id = {n} and alloc_e4 = 3000")).await,
            1,
            "P stays 3000"
        );
    })
    .await;
}
