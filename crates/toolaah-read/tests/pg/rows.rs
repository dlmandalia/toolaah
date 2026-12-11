//! (a) `report_rows` returns the rows `REPORT_SQL` gives, in its order, with `"YYYY-MM-DD"` dates.

use sqlx::{PgPool, Row};
use toolaah_read::pending_delivery::{GroupRow, REPORT_SQL, ReportStore, ReportTx};
use toolaah_read::pg::PgReportStore;

use crate::support::{Seeded, row, seed_report, test_db};

/// Every row of the seed for all parties, in `REPORT_SQL` order.
fn all_parties(s: Seeded) -> Vec<GroupRow> {
    let (a, b, silver, gold) = (Some(s.a), Some(s.b), Some(s.silver), Some(s.gold));
    let (leaf, by_commodity, by_side, grand) = (
        (false, false, false),
        (false, true, false),
        (false, true, true),
        (true, true, true),
    );
    let a_buy = [150_000, 40_000, 110_000, 50_000];
    vec![
        row(
            leaf,
            a,
            "buy",
            silver,
            Some("2026-12-10"),
            [100_000, 40_000, 60_000, 0],
            false,
        ),
        row(
            leaf,
            a,
            "buy",
            silver,
            Some("2026-12-12"),
            [50_000, 0, 50_000, 50_000],
            false,
        ),
        row(by_commodity, a, "buy", silver, None, a_buy, false),
        row(by_side, a, "buy", None, None, a_buy, false),
        row(leaf, a, "sell", gold, None, [30_000, 0, 30_000, 0], true),
        row(
            by_commodity,
            a,
            "sell",
            gold,
            None,
            [30_000, 0, 30_000, 0],
            true,
        ),
        row(by_side, a, "sell", None, None, [30_000, 0, 30_000, 0], true),
        row(
            leaf,
            b,
            "buy",
            gold,
            Some("2026-12-11"),
            [20_000, 0, 20_000, 0],
            false,
        ),
        row(
            by_commodity,
            b,
            "buy",
            gold,
            None,
            [20_000, 0, 20_000, 0],
            false,
        ),
        row(by_side, b, "buy", None, None, [20_000, 0, 20_000, 0], false),
        row(
            grand,
            None,
            "buy",
            None,
            None,
            [170_000, 40_000, 130_000, 50_000],
            false,
        ),
        row(
            grand,
            None,
            "sell",
            None,
            None,
            [30_000, 0, 30_000, 0],
            true,
        ),
    ]
}

/// `REPORT_SQL` run as is on `pool`, every column except `promised_date` (a `date`, which the
/// workspace sqlx cannot decode), with the `grouping` integers as `= 1`.
async fn plain(pool: &PgPool, party: Option<i64>) -> Vec<GroupRow> {
    let rows = sqlx::query(REPORT_SQL)
        .bind(party)
        .fetch_all(pool)
        .await
        .unwrap();
    rows.iter()
        .map(|r| GroupRow {
            g_party: r.get::<i32, _>("g_party") == 1,
            g_date: r.get::<i32, _>("g_date") == 1,
            g_commodity: r.get::<i32, _>("g_commodity") == 1,
            party_id: r.get("party_id"),
            side: r.get("side"),
            commodity_id: r.get("commodity_id"),
            promised_date: None,
            booked: r.get("booked"),
            delivered: r.get("delivered"),
            netted: r.get("netted"),
            pending: r.get("pending"),
            incomplete_qty: r.get("incomplete_qty"),
            short_awaiting_decision: r.get("short_awaiting_decision"),
        })
        .collect()
}

/// `rows` with every `promised_date` cleared, to compare with [`plain`].
fn without_dates(rows: &[GroupRow]) -> Vec<GroupRow> {
    rows.iter()
        .cloned()
        .map(|r| GroupRow {
            promised_date: None,
            ..r
        })
        .collect()
}

#[tokio::test]
async fn pg_report_rows_match_report_sql_and_filter_by_party() {
    let Some(db) = test_db("rows").await else {
        return;
    };
    let s = seed_report(&db.pool).await;
    let all = all_parties(s);
    let store = PgReportStore::new(db.pool.clone());

    let mut tx = store.begin().await.unwrap();
    let got_all = tx.report_rows(None).await.unwrap();
    let got_a = tx.report_rows(Some(s.a)).await.unwrap();
    let got_b = tx.report_rows(Some(s.b)).await.unwrap();
    tx.commit().await.unwrap();

    // All parties: the void T-5 (B, silver, 70000) is in no row.
    assert_eq!(got_all, all);
    assert!(
        !got_all
            .iter()
            .any(|r| r.party_id == Some(s.b) && r.commodity_id == Some(s.silver))
    );

    // Party A: its own rows, then the per-side totals over A only.
    let mut want_a = all[..7].to_vec();
    want_a.push(row(
        (true, true, true),
        None,
        "buy",
        None,
        None,
        [150_000, 40_000, 110_000, 50_000],
        false,
    ));
    want_a.push(row(
        (true, true, true),
        None,
        "sell",
        None,
        None,
        [30_000, 0, 30_000, 0],
        true,
    ));
    assert_eq!(got_a, want_a);

    // Party B: no sell trade, so no sell total.
    let mut want_b = all[7..10].to_vec();
    want_b.push(row(
        (true, true, true),
        None,
        "buy",
        None,
        None,
        [20_000, 0, 20_000, 0],
        false,
    ));
    assert_eq!(got_b, want_b);

    // Same order, flags and sums as REPORT_SQL run on its own.
    assert_eq!(without_dates(&got_all), plain(&db.pool, None).await);
    assert_eq!(without_dates(&got_a), plain(&db.pool, Some(s.a)).await);
    assert_eq!(without_dates(&got_b), plain(&db.pool, Some(s.b)).await);

    db.drop_schema().await;
}
