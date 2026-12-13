//! `PgDayStore::day_rows` (spec R5): only CURRENT invoices dated the day and live DOs whose current
//! version was created on the day in IST, with the R5 field values.

use toolaah_ports::{ErrorCode, IstDate};
use toolaah_recon::eod::{DayStore, DocKind, EodRow};
use toolaah_recon::pg::PgDayStore;
use toolaah_types::{Money, Qty};

use crate::harness::{DAY, test_db};

fn row(kind: DocKind, number: &str, party: &str, qty: i64, total: i64) -> EodRow {
    EodRow {
        kind,
        number: number.to_owned(),
        party: party.to_owned(),
        qty: Qty::from_e4(qty),
        date: DAY,
        lines: vec![],
        total: Money::from_paise(total),
    }
}

/// The rows R5 expects for the seeded day, in (kind, number) order.
pub fn expected_day() -> Vec<EodRow> {
    vec![
        row(DocKind::Invoice, "INV-A", "Party A", 25_000, 123_456),
        row(DocKind::Invoice, "INV-B", "Party B", 0, -500),
        row(DocKind::Do, "DO-1", "Party C", 30_000, 999),
        row(DocKind::Do, "DO-2", "", 0, 0),
    ]
}

fn sorted(mut rows: Vec<EodRow>) -> Vec<EodRow> {
    rows.sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| a.number.cmp(&b.number)));
    rows
}

#[tokio::test]
async fn r5_day_rows_current_invoices_and_live_dos() {
    let Some(db) = test_db("day").await else {
        return;
    };
    db.seed_day().await;
    let store = PgDayStore::new(db.pool.clone());

    // SUPERSEDED INV-S, INV-O of the next day, DO-S (SUPERSEDED), DO-LATE (next IST day),
    // PF-1 (not a DO) and DO-DRAFT are left out.
    let rows = store.day_rows(DAY).await.unwrap();
    assert_eq!(sorted(rows), expected_day());

    // The next day holds only INV-O and DO-LATE (20:00 UTC on the 10th is the 11th in IST).
    let next = IstDate {
        year: 2026,
        month: 12,
        day: 11,
    };
    let mut want = vec![
        row(DocKind::Invoice, "INV-O", "Party A", 2, 2),
        row(DocKind::Do, "DO-LATE", "", 0, 0),
    ];
    for r in &mut want {
        r.date = next;
    }
    assert_eq!(sorted(store.day_rows(next).await.unwrap()), want);

    // A day with nothing on it.
    let empty = IstDate {
        year: 2026,
        month: 12,
        day: 20,
    };
    assert_eq!(store.day_rows(empty).await.unwrap(), vec![]);
    db.drop_schema().await;
}

#[tokio::test]
async fn r5_day_rows_bad_net_paise_is_internal() {
    let Some(db) = test_db("day_bad").await else {
        return;
    };
    let (_, p) = db.seed_party("Party X").await;
    db.seed_invoice(
        "INV-X",
        "2026-12-12",
        p,
        None,
        r#"{"net_paise": 12.5}"#,
        &[],
    )
    .await;
    db.seed_invoice("INV-Y", "2026-12-13", p, None, r#"{"other": 1}"#, &[])
        .await;
    let store = PgDayStore::new(db.pool.clone());
    for day in [12, 13] {
        let e = store
            .day_rows(IstDate {
                year: 2026,
                month: 12,
                day,
            })
            .await
            .unwrap_err();
        assert_eq!(
            (e.code, e.detail.as_ref()),
            (
                ErrorCode::Internal,
                "invoice payload net_paise is not an integer"
            )
        );
    }
    db.drop_schema().await;
}
