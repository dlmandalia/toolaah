//! `PgMetrics` through the `Metrics` port and `PgMetricsStore` on its own: each write read back.

use sqlx::Row;
use toolaah_metrics::metrics::{MetricsStore, RssSample};
use toolaah_metrics::pg::{PgMetricsStore, pg_metrics};
use toolaah_ports::{AiAttemptRow, AttemptOutcome, ErrorCode, LatencyRow, Metrics};
use toolaah_types::Money;

use crate::db;

/// The 16 `metric_latency` columns, in table order.
type LatencyCols = (String, [Option<i64>; 14], String);

fn latency_cols(row: &LatencyRow) -> LatencyCols {
    (
        row.path.clone(),
        [
            row.t0,
            row.t1,
            row.t2,
            row.t3,
            row.t4,
            row.t5,
            row.t6,
            row.t7,
            row.t_commit,
            row.t_pickup,
            row.t_solve0,
            row.t_solve1,
            row.t_alloc_commit,
            row.t_visible,
        ],
        row.outcome.clone(),
    )
}

const STAMPS: [&str; 14] = [
    "t0",
    "t1",
    "t2",
    "t3",
    "t4",
    "t5",
    "t6",
    "t7",
    "t_commit",
    "t_pickup",
    "t_solve0",
    "t_solve1",
    "t_alloc_commit",
    "t_visible",
];

/// The 9 `ai_attempt` columns.
type AiCols = (
    String,
    i32,
    String,
    String,
    String,
    i32,
    i32,
    Option<i32>,
    Option<i64>,
);

async fn ai_rows(db: &crate::support::TestDb) -> Vec<AiCols> {
    sqlx::query_as(
        "select claim_key, attempt_id, provider, model, outcome, ms, queue_ms, tokens, cost_paise \
         from ai_attempt order by attempt_id",
    )
    .fetch_all(&db.pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn latency_mixed_stamps_read_back_column_by_column() {
    let db = db!("latency");
    let port = pg_metrics(db.pool.clone());
    let port: &dyn Metrics = &port;
    let mut row = LatencyRow::default();
    row.path = "wa_reply".to_owned();
    row.t0 = Some(0);
    row.t2 = Some(17);
    row.t5 = Some(i64::MAX);
    row.t_commit = Some(1_234_567_890_123);
    row.t_visible = Some(42);
    row.outcome = "ok".to_owned();
    port.latency(row.clone()).await.unwrap();

    let rows = sqlx::query(
        "select path, t0, t1, t2, t3, t4, t5, t6, t7, t_commit, t_pickup, t_solve0, t_solve1, \
         t_alloc_commit, t_visible, outcome from metric_latency",
    )
    .fetch_all(&db.pool)
    .await
    .unwrap();
    assert_eq!(rows.len(), 1);
    let r = &rows[0];
    let got: LatencyCols = (
        r.get("path"),
        STAMPS.map(|c| r.get::<Option<i64>, _>(c)),
        r.get("outcome"),
    );
    assert_eq!(got, latency_cols(&row));
    db.drop_schema().await;
}

#[tokio::test]
async fn rss_reads_back_with_at_from_now() {
    let db = db!("rss");
    let port = pg_metrics(db.pool.clone());
    let port: &dyn Metrics = &port;
    let before = db.now_micros().await;
    port.rss("core".to_owned(), 734_003_200).await.unwrap();
    let after = db.now_micros().await;

    let rows: Vec<(String, i64, i64)> = sqlx::query_as(
        "select process, rss_bytes, (extract(epoch from at) * 1000000)::bigint from metric_rss",
    )
    .fetch_all(&db.pool)
    .await
    .unwrap();
    assert_eq!(rows.len(), 1);
    let (process, rss_bytes, at) = rows[0].clone();
    assert_eq!(process, "core");
    assert_eq!(rss_bytes, 734_003_200);
    assert!(before <= at && at <= after, "{before} <= {at} <= {after}");
    db.drop_schema().await;
}

#[tokio::test]
async fn ai_attempt_all_set_then_optionals_unset() {
    let db = db!("ai_attempt");
    let port = pg_metrics(db.pool.clone());
    let port: &dyn Metrics = &port;
    let mut full = AiAttemptRow::new(
        "claim-7",
        1,
        "qwen",
        "qwen3-8b",
        AttemptOutcome::Timeout,
        812,
        35,
    );
    full.tokens = Some(1_536);
    full.cost_paise = Some(Money::from_paise(9_876_543_210));
    port.ai_cost(full).await.unwrap();
    assert_eq!(
        ai_rows(&db).await,
        vec![(
            "claim-7".to_owned(),
            1,
            "qwen".to_owned(),
            "qwen3-8b".to_owned(),
            "timeout".to_owned(),
            812,
            35,
            Some(1_536),
            Some(9_876_543_210),
        )]
    );

    let bare = AiAttemptRow::new("claim-7", 2, "gemini", "flash", AttemptOutcome::Busy, 0, 0);
    port.ai_cost(bare).await.unwrap();
    let rows = ai_rows(&db).await;
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[1],
        (
            "claim-7".to_owned(),
            2,
            "gemini".to_owned(),
            "flash".to_owned(),
            "busy".to_owned(),
            0,
            0,
            None,
            None,
        )
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn invalid_rows_are_validation_and_write_nothing() {
    let db = db!("invalid");
    let port = pg_metrics(db.pool.clone());
    let port: &dyn Metrics = &port;
    let mut row = LatencyRow::default();
    row.outcome = "ok".to_owned();
    let err = port.latency(row).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Validation);
    let err = port.rss("core".to_owned(), -1).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Validation);
    let err = port
        .ai_cost(AiAttemptRow::new(
            "",
            1,
            "qwen",
            "m",
            AttemptOutcome::Ok,
            1,
            1,
        ))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Validation);
    assert_eq!(db.count("metric_latency").await, 0);
    assert_eq!(db.count("metric_rss").await, 0);
    assert_eq!(db.count("ai_attempt").await, 0);
    db.drop_schema().await;
}

#[tokio::test]
async fn missing_table_is_internal_with_a_fixed_detail() {
    let db = db!("no_0013", false);
    let store = PgMetricsStore::new(db.pool.clone());
    let mut row = LatencyRow::default();
    row.path = "wa_reply".to_owned();
    row.outcome = "ok".to_owned();
    let errs = [
        store.insert_latency(&row).await.unwrap_err(),
        store
            .insert_rss(&RssSample {
                process: "core".to_owned(),
                rss_bytes: 1,
            })
            .await
            .unwrap_err(),
        store
            .insert_ai_attempt(&AiAttemptRow::new(
                "c",
                1,
                "p",
                "m",
                AttemptOutcome::Ok,
                1,
                1,
            ))
            .await
            .unwrap_err(),
    ];
    for err in errs {
        assert_eq!(err.code, ErrorCode::Internal);
        assert_eq!(err.detail, "database error");
        for leak in [
            "metric_latency",
            "metric_rss",
            "ai_attempt",
            "insert",
            db.url.as_str(),
        ] {
            assert!(!err.detail.contains(leak), "detail leaks {leak:?}");
        }
    }
    db.drop_schema().await;
}
