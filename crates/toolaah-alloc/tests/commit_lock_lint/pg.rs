//! One real `PgCommitStore::save` on PG16 through a recording `Tx`: the recorded `(table, key)`
//! sequence passes the lock-order rule, and `pg_locks` of the save backend, read from a second
//! connection after `save` and before COMMIT, holds only the expected relation locks. The capture
//! is written to `evidence/CR-197/pg_locks.txt` before any assertion.

#[allow(dead_code)]
#[path = "../pg/support.rs"]
mod support;

use std::fmt::Write as _;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use toolaah_alloc::commit::{CommitStore, NewAllocation};
use toolaah_alloc::pg::PgCommitStore;
use toolaah_ports::{Error, Param, Tx};
use toolaah_types::{BarId, TradeId, Version};

use crate::lint::{check_lock_order, classify, lock_order, manifest_dir, rank};
use support::{TODAY, World, begin, sell, test_db};

/// The save backend's pid, asked through the same `Tx` after `save`.
const BACKEND_PID: &str = "SELECT pg_backend_pid()::bigint";

/// Relation locks of backend `$1` resolved to their owning table: the table itself, an index's
/// `indrelid`, or the table an identity / serial sequence belongs to (`pg_depend`).
const LOCKS_SQL: &str = "SELECT l.locktype, coalesce(c.relname::text, ''), \
     coalesce(o.relname::text, ''), l.mode, l.granted \
     FROM pg_locks l \
     LEFT JOIN pg_class c ON c.oid = l.relation \
     LEFT JOIN pg_index i ON c.relkind = 'i' AND i.indexrelid = c.oid \
     LEFT JOIN pg_depend d ON c.relkind = 'S' AND d.classid = 'pg_class'::regclass \
     AND d.objid = c.oid AND d.refclassid = 'pg_class'::regclass AND d.deptype IN ('a', 'i') \
     LEFT JOIN pg_class o ON o.oid = CASE c.relkind WHEN 'i' THEN i.indrelid \
     WHEN 'S' THEN d.refobjid ELSE c.oid END \
     WHERE l.pid = $1 \
     ORDER BY l.locktype, coalesce(o.relname::text, ''), coalesce(c.relname::text, ''), l.mode";

/// Relation modes at or above `RowExclusiveLock`.
const WRITE_OR_STRONGER: &[&str] = &[
    "RowExclusiveLock",
    "ShareUpdateExclusiveLock",
    "ShareLock",
    "ShareRowExclusiveLock",
    "ExclusiveLock",
    "AccessExclusiveLock",
];

/// `(locktype, relation, owning table, mode, granted)` of one `pg_locks` row.
type Lock = (String, String, String, String, bool);

/// Every `(sql, params)` the wrapped `Tx` ran, in order.
type Log = Arc<Mutex<Vec<(&'static str, Vec<Param>)>>>;

/// `Tx` that logs each statement and delegates to the wrapped `support::PoolTx`.
struct RecordingTx {
    inner: Box<dyn Tx>,
    log: Log,
}

impl RecordingTx {
    fn record(&self, sql: &'static str, params: &[Param]) {
        self.log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((sql, params.to_vec()));
    }
}

#[async_trait]
impl Tx for RecordingTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        self.inner.commit().await
    }

    async fn execute(&mut self, sql: &'static str, params: &[Param]) -> Result<u64, Error> {
        self.record(sql, params);
        self.inner.execute(sql, params).await
    }

    async fn fetch_i64(
        &mut self,
        sql: &'static str,
        params: &[Param],
    ) -> Result<Option<i64>, Error> {
        self.record(sql, params);
        self.inner.fetch_i64(sql, params).await
    }
}

fn row(bar: i64, trade: i64, version: i32, package: Option<i64>) -> NewAllocation {
    NewAllocation {
        bar_id: BarId::new(bar),
        trade_id: TradeId::new(trade),
        pinned: false,
        delivery_date: TODAY,
        trade_version: Version::new(version),
        package_qty: package.map(support::qty),
    }
}

/// `(table, key)` of each locking statement: the table from the classifier, the key its first
/// `bigint` parameter (the trade id of `FOR SHARE`, the bar id of an allocation insert).
fn table_keys(log: &[(&'static str, Vec<Param>)]) -> Vec<(String, i64)> {
    log.iter()
        .filter_map(|(sql, params)| {
            let (table, _) = classify(sql).unwrap_or_else(|e| panic!("{e}"))?;
            let key = match params.first() {
                Some(Param::I64(k)) => *k,
                other => panic!("no bigint key on `{sql}`: {other:?}"),
            };
            Some((table, key))
        })
        .collect()
}

fn lock_table(locks: &[Lock], order: &[String]) -> String {
    let mut out = String::from("locktype\trelation\towning table\trank\tmode\tgranted\n");
    for (locktype, relation, owner, mode, granted) in locks {
        let r = rank(order, owner).map_or_else(|| "-".to_owned(), |r| r.to_string());
        writeln!(
            out,
            "{locktype}\t{relation}\t{owner}\t{r}\t{mode}\t{granted}"
        )
        .unwrap();
    }
    out
}

#[tokio::test]
async fn commit_lock_lint_pg_save_order_and_pg_locks() {
    let Some(db) = test_db("cr197_save").await else {
        return;
    };
    let order = lock_order();
    let w = World::seed(&db).await;
    let t1 = db.trade(sell(w.usha, w.silver, 1, 600_000)).await;
    let t2 = db.trade(sell(w.usha, w.silver, 2, 600_000)).await;
    let mut bars = Vec::new();
    for seq in 1..=4 {
        bars.push(
            db.bar(w.silver, w.silver_receipt, seq, &format!("B{seq}"), 300_000)
                .await,
        );
    }
    let (v1, v2) = (db.trade_version(t1).await, db.trade_version(t2).await);
    // Neither ascending by bar id nor by trade id, with both insert statements.
    let rows = [
        row(bars[2], t2, v2, Some(300_000)),
        row(bars[0], t2, v2, None),
        row(bars[3], t1, v1, Some(300_000)),
        row(bars[1], t1, v1, None),
    ];

    let log: Log = Arc::default();
    let store = PgCommitStore::new(db.pool.clone());
    let mut tx: Box<dyn Tx> = Box::new(RecordingTx {
        inner: Box::new(begin(&db.pool).await),
        log: log.clone(),
    });
    let saved = store.save(&mut tx, &rows).await.unwrap();
    assert_eq!(saved.len(), 4, "saved rows: {saved:?}");
    let recorded = log.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let seq = table_keys(&recorded);

    let pid = tx.fetch_i64(BACKEND_PID, &[]).await.unwrap().unwrap();
    let pid = i32::try_from(pid).unwrap();
    let locks: Vec<Lock> = sqlx::query_as(LOCKS_SQL)
        .bind(pid)
        .fetch_all(&db.pool)
        .await
        .unwrap();
    let (version, server_version): (String, String) =
        sqlx::query_as("SELECT version(), current_setting('server_version')")
            .fetch_one(&db.pool)
            .await
            .unwrap();
    let shown = format!(
        "# CR-197 R-1 pg_locks of the PgCommitStore::save backend (pid {pid})\n\
         # Session: support::begin, BEGIN ISOLATION LEVEL READ COMMITTED, through a recording Tx.\n\
         # Captured after save returned Ok and before COMMIT, from a second pool connection.\n\
         # Server: {version} (server_version {server_version})\n\
         # Trades {t1} < {t2}; bars {bars:?}; rows passed as {:?}\n\
         # Recorded (table, key) sequence: {seq:?}\n\
         # Query: {LOCKS_SQL}\n{}",
        rows.iter()
            .map(|r| (r.bar_id.get(), r.trade_id.get()))
            .collect::<Vec<_>>(),
        lock_table(&locks, &order)
    );
    let path = manifest_dir().join("../../evidence/CR-197");
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(path.join("pg_locks.txt"), &shown).unwrap();
    println!("{shown}");

    // Requirement 6: the runtime order.
    let inversions = check_lock_order(&order, &seq);
    assert!(
        inversions.is_empty(),
        "inversions {inversions:?} in {seq:?}"
    );
    let mut want = vec![("trade".to_owned(), t1), ("trade".to_owned(), t2)];
    want.extend(bars.iter().map(|b| ("allocation".to_owned(), *b)));
    assert_eq!(seq, want, "recorded (table, key) sequence");

    // Requirement 7: the locks held before COMMIT.
    let held = |table: &str, mode: &str| {
        locks
            .iter()
            .any(|l| l.0 == "relation" && l.2 == table && l.3 == mode)
    };
    assert!(
        held("trade", "RowShareLock"),
        "trade RowShareLock:\n{shown}"
    );
    assert!(
        held("allocation", "RowExclusiveLock"),
        "allocation RowExclusiveLock:\n{shown}"
    );
    let (low, high) = (
        rank(&order, "trade").unwrap(),
        rank(&order, "allocation").unwrap(),
    );
    for (locktype, relation, owner, mode, _) in &locks {
        match locktype.as_str() {
            "relation" => {
                let r = rank(&order, owner).unwrap_or_else(|| {
                    panic!("{relation} ({owner}) {mode}: owner not in lock_order.txt\n{shown}")
                });
                assert!(
                    r >= low,
                    "{relation} ({owner}, rank {r}) is ranked before trade (rank {low})\n{shown}"
                );
                assert!(
                    r <= high,
                    "{relation} ({owner}, rank {r}) is ranked after allocation (rank {high})\n{shown}"
                );
                assert!(
                    owner == "allocation" || !WRITE_OR_STRONGER.contains(&mode.as_str()),
                    "{relation} ({owner}) holds {mode}; only allocation may write\n{shown}"
                );
            }
            "virtualxid" | "transactionid" => {
                assert_eq!(mode, "ExclusiveLock", "{locktype} lock\n{shown}");
            }
            other => panic!("unexpected {other} lock {mode} on {relation}\n{shown}"),
        }
    }

    tx.commit().await.unwrap();
    let mut stored: Vec<(i64, i64)> = db
        .allocation_rows()
        .await
        .iter()
        .map(|a| (a.bar_id, a.trade_id))
        .collect();
    stored.sort_unstable();
    let mut expect: Vec<(i64, i64)> = rows
        .iter()
        .map(|r| (r.bar_id.get(), r.trade_id.get()))
        .collect();
    expect.sort_unstable();
    assert_eq!(stored, expect, "allocation rows after COMMIT");
    db.drop_schema().await;
}
