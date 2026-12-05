//! R13: `EXPLAIN (ANALYZE, BUFFERS, FORMAT TEXT)` of `REPORT_SQL` on the fixture, all-party
//! (`$1` null) and party-filtered (`counterparty_id = $1`), in the report's READ ONLY RR
//! transaction as `toolaah_app`. Both plans go to `evidence/U3.31/`. The 5-yr plans are with the
//! benches (README "Not covered").

use sqlx::{AssertSqlSafe, Connection, PgConnection};
use toolaah_read::pending_delivery::{BEGIN_SQL, REPORT_SQL, STATEMENT_TIMEOUT_SQL};

use crate::fixture::{Short, seed};
use crate::harness::TestDb;
use crate::support::evidence;

async fn explain(c: &mut PgConnection, party: Option<i64>) -> String {
    let mut tx = c.begin().await.unwrap();
    sqlx::query(BEGIN_SQL).execute(&mut *tx).await.unwrap();
    sqlx::query(STATEMENT_TIMEOUT_SQL)
        .execute(&mut *tx)
        .await
        .unwrap();
    let lines: Vec<String> = sqlx::query_scalar(AssertSqlSafe(format!(
        "EXPLAIN (ANALYZE, BUFFERS, FORMAT TEXT)\n{REPORT_SQL}"
    )))
    .bind(party)
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    lines.join("\n")
}

fn write(file: &str, title: &str, plan: &str) {
    let text = format!(
        "# R13 {title} (U3.31; 04-lld/10-delta-v053-data.md §3, §6)\n\
         # EXPLAIN (ANALYZE, BUFFERS, FORMAT TEXT) of toolaah_read::pending_delivery::REPORT_SQL\n\
         # as toolaah_app in the READ ONLY REPEATABLE READ report transaction, on the U3.31\n\
         # PRD fixture (8 trades). Not the 5-yr data set.\n\n{plan}\n"
    );
    std::fs::write(evidence(file), text).unwrap();
}

pub async fn r13_explain_both_plans() {
    let db = TestDb::new().await;
    let admin = db.admin_pool().await;
    let mut app = db.app_conn().await;
    let fx = seed(&admin, &mut app, Short::With).await;

    let all = explain(&mut app, None).await;
    let party = explain(&mut app, Some(fx.a)).await;
    for plan in [&all, &party] {
        assert!(plan.contains("Execution Time"), "{plan}");
        assert!(plan.contains("trade"), "{plan}");
    }
    assert!(party.contains("counterparty_id"), "{party}");
    write("explain_all_party.txt", "all-party plan ($1 = null)", &all);
    write(
        "explain_party_filtered.txt",
        &format!("party-filtered plan ($1 = party A, id {})", fx.a),
        &party,
    );
}
