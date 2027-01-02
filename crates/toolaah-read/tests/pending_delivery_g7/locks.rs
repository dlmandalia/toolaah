//! R6: `pg_locks` of a report transaction held open between its statements and COMMIT (data.md
//! §5): relation `AccessShareLock` only, no row, write or advisory lock. The capture after the
//! report statement is written to `evidence/U3.31/pg_locks.txt`; the actor reads of §5
//! (`party_contact`, `dest_jid`) then run in the same transaction and are checked the same way.

use std::fmt::Write as _;

use sqlx::PgPool;
use toolaah_read::pending_delivery::{ReportStore, ReportTx};
use toolaah_read::pg::PgReportStore;

use crate::fixture::{Short, seed};
use crate::harness::{APP_ROLE, TestDb};
use crate::support::evidence;

/// `(locktype, relation, mode, granted)` of backend `pid`.
type Lock = (String, String, String, bool);

async fn locks_of(admin: &PgPool, pid: i32) -> Vec<Lock> {
    sqlx::query_as(
        "SELECT locktype, coalesce(relation::regclass::text, ''), mode, granted \
         FROM pg_locks WHERE pid = $1 \
         ORDER BY locktype, coalesce(relation::regclass::text, ''), mode",
    )
    .bind(pid)
    .fetch_all(admin)
    .await
    .unwrap()
}

/// Relation locks are `AccessShareLock`; the only other lock is the backend's own virtualxid.
fn assert_read_only(locks: &[Lock], read: &[&str], shown: &str) {
    let relations: Vec<&str> = locks
        .iter()
        .filter(|l| l.0 == "relation")
        .map(|l| l.1.as_str())
        .collect();
    for table in read {
        assert!(relations.contains(table), "{table} read: {shown}");
    }
    for (locktype, relation, mode, _) in locks {
        match locktype.as_str() {
            "relation" => assert_eq!(mode, "AccessShareLock", "{relation}: {shown}"),
            // The backend's own virtual transaction id; not a row or write lock.
            "virtualxid" => assert_eq!(mode, "ExclusiveLock", "{shown}"),
            other => panic!("unexpected {other} lock {mode}: {shown}"),
        }
    }
}

fn table(locks: &[Lock]) -> String {
    let mut out = String::from("locktype\trelation\tmode\tgranted\n");
    for (locktype, relation, mode, granted) in locks {
        writeln!(out, "{locktype}\t{relation}\t{mode}\t{granted}").unwrap();
    }
    out
}

pub async fn r6_pg_locks_access_share_only() {
    let db = TestDb::new().await;
    let admin = db.admin_pool().await;
    let mut app = db.app_conn().await;
    seed(&admin, &mut app, Short::With).await;
    let store = PgReportStore::new(db.app_pool(1).await);

    // The report's transaction, paused after its statement and before COMMIT (ReportTx seam).
    let mut tx = store.begin().await.unwrap();
    let rows = tx.report_rows(None).await.unwrap();
    assert!(!rows.is_empty());

    let pids: Vec<i32> = sqlx::query_scalar(
        "SELECT pid FROM pg_stat_activity \
         WHERE datname = $1 AND usename = $2 AND state = 'idle in transaction'",
    )
    .bind(&db.name)
    .bind(APP_ROLE)
    .fetch_all(&admin)
    .await
    .unwrap();
    assert_eq!(pids.len(), 1, "one open report transaction: {pids:?}");
    let pid = pids[0];
    let locks = locks_of(&admin, pid).await;
    let shown = format!(
        "# R6 pg_locks of the report backend (U3.31; 04-lld/10-delta-v053-data.md §5)\n\
         # Session: {APP_ROLE}, READ ONLY REPEATABLE READ (BEGIN_SQL, STATEMENT_TIMEOUT_SQL),\n\
         # after report_rows(None) through toolaah_read::pg::PgReportTx, before COMMIT.\n\
         # Query (admin session): SELECT locktype, relation::regclass, mode, granted\n\
         # FROM pg_locks WHERE pid = <report backend>.\n{}",
        table(&locks)
    );
    std::fs::write(evidence("pg_locks.txt"), &shown).unwrap();
    // 0227_due_scan_perf: `trade_delivery_v` takes its allocation and bar figures from
    // `trade_alloc_sum` (evidence/CR-218/pg_locks.txt).
    assert_read_only(
        &locks,
        &["trade", "trade_alloc_sum", "trade_delivery_v"],
        &shown,
    );

    // The §5 actor reads in the same transaction.
    let parties = tx.party_ids_for_number("+919800000001").await;
    assert!(
        parties.is_ok(),
        "party_ids_for_number as {APP_ROLE}: {parties:?} (evidence/U3.31/defects.md: party_contact grant)"
    );
    let class = tx.dest_class("120363000000000001@g.us").await;
    assert!(class.is_ok(), "dest_class as {APP_ROLE}: {class:?}");
    let locks = locks_of(&admin, pid).await;
    assert_read_only(
        &locks,
        &["party_contact", "dest_jid", "trade"],
        &table(&locks),
    );
    tx.commit().await.unwrap();
}
