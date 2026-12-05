//! R1-R3 on the report's own rows (data.md §2-§4): the short-closed trade adds nothing, grand
//! equals the section sums, the predicate and FR-17 identities hold inside one REPEATABLE READ
//! snapshot while deliveries commit, and the 'No date' row is its own grouping row (n1).

use sqlx::{Connection, PgConnection, PgPool};
use toolaah_read::pending_delivery::{
    BEGIN_SQL, GroupRow, PendingDelivery, Report, ReportStore, ReportTx,
};
use toolaah_read::pg::PgReportStore;

use crate::fixture::{Fixture, KG, Short, deliver, seed};
use crate::harness::TestDb;
use crate::support::{Audits, date_rows, grand, rows, sections, working};

/// The fixture in `db`, a 2-session `toolaah_app` pool, the all-party rows and the HTTP body.
async fn seeded(db: &TestDb, short: Short) -> (Fixture, PgPool, Vec<GroupRow>, String) {
    let admin = db.admin_pool().await;
    let mut app = db.app_conn().await;
    let fx = seed(&admin, &mut app, short).await;
    let pool = db.app_pool(2).await;
    let rows = rows(&pool, None).await;
    let service = PendingDelivery::new(PgReportStore::new(pool.clone()), Audits::default());
    let body = service.http("", &[], b"").await.unwrap();
    (fx, pool, rows, body)
}

/// Every total equals the sum of the rows under it: grand per side = its party sections, a
/// section = its working lines, a working line = its date rows, and booked - delivered = pending
/// on each working line.
fn assert_sums(rows: &[GroupRow]) {
    for side in ["buy", "sell"] {
        let g = grand(rows, side);
        let secs = sections(rows, side);
        assert_eq!(
            g.pending,
            secs.iter().map(|s| s.pending).sum::<i64>(),
            "{side} grand pending"
        );
        assert_eq!(
            g.booked,
            secs.iter().map(|s| s.booked).sum::<i64>(),
            "{side} grand booked"
        );
        assert_eq!(
            g.delivered,
            secs.iter().map(|s| s.delivered).sum::<i64>(),
            "{side} grand delivered"
        );
        for s in secs {
            let lines: Vec<&GroupRow> = rows
                .iter()
                .filter(|r| {
                    !r.g_party
                        && !r.g_commodity
                        && r.g_date
                        && r.party_id == s.party_id
                        && r.side == side
                })
                .collect();
            assert_eq!(s.pending, lines.iter().map(|l| l.pending).sum::<i64>());
            for l in lines {
                let party = l.party_id.unwrap();
                let commodity = l.commodity_id.unwrap();
                let dates = date_rows(rows, party, side, commodity);
                assert_eq!(l.pending, dates.iter().map(|d| d.pending).sum::<i64>());
                assert_eq!(l.booked - l.delivered, l.pending, "working line");
            }
        }
    }
}

/// Figures read from the view inside the caller's transaction.
#[derive(Debug, PartialEq, Eq)]
struct Identities {
    /// `SUM(qty)`, `SUM(delivered_qty)`, `SUM(pending)` over predicate rows.
    predicate: (i64, i64, i64),
    /// `SUM(pending)` and `SUM(GREATEST(qty - delivered_qty - short_closed_qty, 0))` over all rows.
    all_rows_pending: (i64, i64),
    /// Rows where `delivered_qty + pending + short_closed_qty <> qty` (FR-17).
    fr17_violations: i64,
    /// All `trade_delivery_v` rows.
    rows: i64,
}

async fn identities(c: &mut PgConnection) -> Identities {
    let predicate: (i64, i64, i64) = sqlx::query_as(
        "SELECT coalesce(sum(t.qty), 0)::bigint, coalesce(sum(d.delivered_qty), 0)::bigint, \
         coalesce(sum(d.pending), 0)::bigint \
         FROM trade t JOIN trade_delivery_v d ON d.trade_id = t.id \
         WHERE NOT t.void AND NOT d.closed_short AND d.pending > 0",
    )
    .fetch_one(&mut *c)
    .await
    .unwrap();
    let (p, clamp, fr17_violations, rows): (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT coalesce(sum(d.pending), 0)::bigint, \
         coalesce(sum(greatest(t.qty - d.delivered_qty - d.short_closed_qty, 0)), 0)::bigint, \
         count(*) FILTER (WHERE d.delivered_qty + d.pending + d.short_closed_qty <> t.qty), \
         count(*) \
         FROM trade t JOIN trade_delivery_v d ON d.trade_id = t.id",
    )
    .fetch_one(&mut *c)
    .await
    .unwrap();
    Identities {
        predicate,
        all_rows_pending: (p, clamp),
        fr17_violations,
        rows,
    }
}

fn assert_identities(i: &Identities, rows: &[GroupRow]) {
    let (qty, delivered, pending) = i.predicate;
    assert_eq!(
        qty - delivered,
        pending,
        "SUM(qty) - SUM(delivered_qty) = SUM(pending)"
    );
    assert_eq!(
        pending,
        grand(rows, "buy").pending + grand(rows, "sell").pending,
        "report grand = predicate pending"
    );
    assert_eq!(i.all_rows_pending.0, i.all_rows_pending.1, "GREATEST clamp");
    assert_eq!(i.fr17_violations, 0, "FR-17 on every view row");
}

pub async fn r1_short_closed_absent() {
    let with = TestDb::new().await;
    let without = TestDb::new().await;
    let (fw, _, rows_with, body_with) = seeded(&with, Short::With).await;
    let (fo, _, rows_without, body_without) = seeded(&without, Short::Without).await;
    assert!(fw.short.is_some() && fo.short.is_none());
    assert_eq!((fw.a, fw.b, fw.silver), (fo.a, fo.b, fo.silver), "same ids");

    assert_eq!(rows_with, rows_without, "every report row");
    assert_eq!(body_with, body_without, "the HTTP body");

    // The figures the short trade (7 booked, 6.8 delivered, 2026-12-10) would have moved.
    let sell = grand(&rows_with, "sell");
    assert_eq!(
        (sell.booked, sell.delivered, sell.pending),
        (150 * KG, 45 * KG, 105 * KG)
    );
    let line = working(&rows_with, fw.a, "sell", fw.silver);
    assert_eq!(
        (line.booked, line.delivered, line.pending),
        (100 * KG, 35 * KG, 65 * KG)
    );
    let dates = date_rows(&rows_with, fw.a, "sell", fw.silver);
    let dec10 = dates
        .iter()
        .find(|r| r.promised_date.as_deref() == Some("2026-12-10"))
        .unwrap();
    assert_eq!(
        (dec10.booked, dec10.delivered, dec10.pending),
        (60 * KG, 35 * KG, 25 * KG)
    );
    let no_date = dates.iter().find(|r| r.promised_date.is_none()).unwrap();
    assert_eq!(no_date.pending, 5 * KG);
}

pub async fn r2_grand_equals_section_sums() {
    let db = TestDb::new().await;
    let (fx, _, rows, _) = seeded(&db, Short::With).await;
    assert_sums(&rows);
    let sell = sections(&rows, "sell");
    let buy = sections(&rows, "buy");
    let by_party = |secs: &[&GroupRow], p: i64| {
        secs.iter()
            .find(|s| s.party_id == Some(p))
            .map(|s| s.pending)
            .unwrap()
    };
    assert_eq!(by_party(&sell, fx.a), 65 * KG);
    assert_eq!(by_party(&sell, fx.b), 40 * KG);
    assert_eq!(by_party(&buy, fx.a), 30 * KG);
    assert_eq!(by_party(&buy, fx.b), 15 * KG);
    assert_eq!(grand(&rows, "sell").pending, 105 * KG);
    assert_eq!(grand(&rows, "buy").pending, 45 * KG);
}

pub async fn r2_predicate_and_fr17_identities() {
    let db = TestDb::new().await;
    let (_, pool, _, _) = seeded(&db, Short::With).await;
    let store = PgReportStore::new(pool);
    let mut tx = store.begin().await.unwrap();
    let rows = tx.report_rows(None).await.unwrap();
    tx.commit().await.unwrap();
    let mut c = db.app_conn().await;
    let mut raw = c.begin().await.unwrap();
    sqlx::query(BEGIN_SQL).execute(&mut *raw).await.unwrap();
    let i = identities(&mut raw).await;
    raw.commit().await.unwrap();
    assert_identities(&i, &rows);
    assert_eq!(i.predicate, (150 * KG + 45 * KG, 45 * KG, 150 * KG));
    assert_eq!(i.rows, 8, "7 fixture trades + the short-closed one");
}

pub async fn r2_rr_snapshot_under_concurrent_deliveries() {
    let db = TestDb::new().await;
    let (fx, pool, _, _) = seeded(&db, Short::With).await;
    let store = PgReportStore::new(pool.clone());

    // The report transaction and a second READ ONLY RR transaction for the view, both open
    // before the first delivery commits.
    let mut tx = store.begin().await.unwrap();
    let before = tx.report_rows(None).await.unwrap();
    let mut c = db.app_conn().await;
    let mut raw = c.begin().await.unwrap();
    sqlx::query(BEGIN_SQL).execute(&mut *raw).await.unwrap();
    let ids_before = identities(&mut raw).await;
    assert_sums(&before);
    assert_identities(&ids_before, &before);

    // A second connection commits 10 deliveries of 1 kg on A's 2026-12-15 sell.
    let mut writer_conn = db.admin_conn().await;
    let later = fx.a_sell_later;
    let writer = tokio::spawn(async move {
        for _ in 0..10 {
            deliver(&mut writer_conn, later, KG, "RELEASED").await;
            tokio::task::yield_now().await;
        }
        writer_conn
    });
    let mut reads = 0;
    loop {
        let finished = writer.is_finished();
        let now = tx.report_rows(None).await.unwrap();
        assert_eq!(now, before, "report rows inside one snapshot");
        assert_sums(&now);
        let ids = identities(&mut raw).await;
        assert_eq!(ids, ids_before, "view inside one snapshot");
        assert_identities(&ids, &now);
        reads += 1;
        if finished {
            break;
        }
    }
    let writer_conn = writer.await.unwrap();
    assert!(reads >= 2, "read while the writer ran");
    let committed: i64 = sqlx::query_scalar("SELECT count(*) FROM allocation WHERE trade_id = $1")
        .bind(later)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(committed, 10, "all 10 deliveries committed");
    assert_eq!(tx.report_rows(None).await.unwrap(), before);
    assert_eq!(identities(&mut raw).await, ids_before);
    tx.commit().await.unwrap();
    raw.commit().await.unwrap();
    writer_conn.close().await.unwrap();

    // A fresh run sees the 10 kg.
    let after = rows(&pool, None).await;
    assert_sums(&after);
    assert_eq!(
        grand(&after, "sell").pending,
        grand(&before, "sell").pending - 10 * KG
    );
    assert_eq!(
        grand(&after, "sell").delivered,
        grand(&before, "sell").delivered + 10 * KG
    );
    let mut c = db.app_conn().await;
    let mut raw = c.begin().await.unwrap();
    sqlx::query(BEGIN_SQL).execute(&mut *raw).await.unwrap();
    let ids_after = identities(&mut raw).await;
    raw.commit().await.unwrap();
    assert_identities(&ids_after, &after);
    assert_eq!(ids_after.predicate.2, ids_before.predicate.2 - 10 * KG);
}

pub async fn r3_no_date_row_not_merged() {
    let db = TestDb::new().await;
    let (fx, _, rows, _) = seeded(&db, Short::With).await;
    let dates = date_rows(&rows, fx.a, "sell", fx.silver);
    let shape: Vec<(Option<&str>, i64)> = dates
        .iter()
        .map(|r| (r.promised_date.as_deref(), r.pending))
        .collect();
    assert_eq!(
        shape,
        vec![
            (Some("2026-12-10"), 25 * KG),
            (Some("2026-12-15"), 35 * KG),
            (None, 5 * KG),
        ],
        "dated rows ascending, then 'No date'; 5 kg is in no dated row"
    );
    // n1: the 'No date' row is g_date = 0 with a null promised_date.
    let no_date = dates.iter().find(|r| r.promised_date.is_none()).unwrap();
    assert!(!no_date.g_date && !no_date.g_party && !no_date.g_commodity);
    assert_eq!(no_date.booked, 5 * KG);
    // The rollup over dates has g_date = 1 and equals dated + 'No date'.
    let line = working(&rows, fx.a, "sell", fx.silver);
    assert!(line.g_date && line.promised_date.is_none());
    assert_eq!(line.pending, 25 * KG + 35 * KG + 5 * KG);
    // The 2026-12-15 sell and the 'No date' sell are the trades behind those rows.
    assert_ne!(fx.a_sell_later, fx.a_sell_no_date);

    let report = Report::from_rows(rows.clone());
    let section = report
        .sections
        .iter()
        .find(|s| s.party_id == fx.a && s.side == "sell")
        .unwrap();
    let listed: Vec<Option<&str>> = section.commodities[0]
        .rows
        .iter()
        .map(|r| r.promised_date.as_deref())
        .collect();
    assert_eq!(listed, vec![Some("2026-12-10"), Some("2026-12-15"), None]);
}
