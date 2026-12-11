//! `PgSeries::next` under two concurrent transactions: a number is never handed out twice.

use std::sync::Arc;
use std::time::Duration;

use toolaah_docs::pg::PgSeries;
use toolaah_ports::{DocKind, ErrorCode, Series};
use toolaah_types::IssuerId;

use crate::db;

const FY: &str = "2026-27";

/// Waits 200 ms of wall time on tokio's timer.
async fn wait_200ms() {
    tokio::time::sleep_until(tokio::time::Instant::now() + Duration::from_millis(200)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn race_seeded_key_hands_out_78_then_79() {
    let db = db!("race_seeded");
    let issuer = db.issuer().await;
    db.series(issuer, "DO", FY, 78).await;
    let series: Arc<dyn Series> = Arc::new(PgSeries::new());
    let id = IssuerId::new(issuer);

    let mut a = db.tx().await;
    let first = series.next(&mut a, id, DocKind::Do, FY).await.unwrap();

    let mut b = db.tx().await;
    let s = Arc::clone(&series);
    let task = tokio::spawn(async move {
        let n = s.next(&mut b, id, DocKind::Do, FY).await;
        if n.is_ok() {
            b.commit().await.unwrap();
        }
        n
    });
    wait_200ms().await;
    assert!(!task.is_finished(), "B must wait for A's series lock");
    a.commit().await.unwrap();
    let second = task.await.unwrap().unwrap();

    let mut got = vec![first, second];
    got.sort_unstable();
    assert_eq!(got, vec![78, 79]);
    assert_eq!(db.series_row(issuer, "DO", FY).await.map(|r| r.0), Some(80));
    db.drop_schema().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn race_new_key_gives_one_and_series_conflict() {
    let db = db!("race_new_key");
    let issuer = db.issuer().await;
    let series: Arc<dyn Series> = Arc::new(PgSeries::new());
    let id = IssuerId::new(issuer);

    let mut a = db.tx().await;
    let first = series.next(&mut a, id, DocKind::Do, FY).await;

    let mut b = db.tx().await;
    let s = Arc::clone(&series);
    let task = tokio::spawn(async move {
        let n = s.next(&mut b, id, DocKind::Do, FY).await;
        if n.is_ok() {
            b.commit().await.unwrap();
        }
        n
    });
    wait_200ms().await;
    assert!(
        !task.is_finished(),
        "B must wait for A's uncommitted insert"
    );
    a.commit().await.unwrap();
    let second = task.await.unwrap();

    let outcomes = [first, second];
    assert_eq!(outcomes.iter().filter(|r| **r == Ok(1)).count(), 1);
    assert_eq!(
        outcomes
            .iter()
            .filter(|r| matches!(r, Err(e) if e.code == ErrorCode::SeriesConflict))
            .count(),
        1
    );
    assert_eq!(db.series_row(issuer, "DO", FY).await.map(|r| r.0), Some(2));
    db.drop_schema().await;
}
