//! C-N1 / U0.13 `msg_claim -> outbox` lock order on PostgreSQL 16 (contracts/sql/lock_order.txt,
//! 0020): the forward order seen in `pg_locks`, forward contention with no deadlock or lock timeout,
//! and the inverted order failing every time.

use std::sync::Arc;
use std::time::Duration;

use sqlx::{PgPool, Postgres, Transaction};
use tokio::sync::{Barrier, oneshot};
use tokio::time::timeout;
use toolaah_outbox::handoff::{HandoffOutcome, HandoffStore};
use toolaah_outbox::pg::{PgHandoffStore, PgOutboxStore};
use toolaah_outbox::queue::Queue;
use toolaah_ports::Param;

use crate::harness::{lock_waiters, pg_locks_block, rel_modes, run, waits_on_lock};
use crate::stack::{
    BenchStore, NoJitter, TestLedger, TestTx, clock, handoff, open_gate, pause, seed_row,
    seed_rows, sqlstate,
};

/// Lock statements of the inverted race. The workspace lock-order lint reads lock clauses in file
/// order, so `msg_claim` stays above `outbox` here; `inverted` runs them in the reverse order on
/// purpose, to show that order cannot pass.
const SHARE_CLAIM: &str = "SELECT 1 FROM msg_claim WHERE key = $1 FOR SHARE";
const LOCK_OUTBOX: &str = "SELECT id FROM outbox WHERE id = $1 FOR UPDATE";

/// The save-shaped writer: the `msg_claim` row, then the same outbox row (holding_done's `DONE`).
const SAVE_CLAIM: &str = "UPDATE msg_claim SET updated_at = now() WHERE key = $1";
const SAVE_DONE: &str = "UPDATE outbox SET state = 'DONE', claim_until = NULL \
     WHERE id = $1 AND state IN ('NEW', 'CLAIMED')";

const KEYS: usize = 4;
const ROUNDS: usize = 30;
const INVERTED_RUNS: usize = 20;
/// Longest wait for the held handoffs to reach their gate read.
const STEP: Duration = Duration::from_secs(5);

/// (a) One handoff txn driven step by step in N1 order; `pg_locks` after each lock step.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL 16: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn lock_order_forward_pg_locks() {
    run("lo_forward_locks", |db| async move {
        let pool = db.app_pool(1).await;
        let mut mon = db.su().await;
        let rows = seed_rows(&mut db.su().await, "fw-", 1).await;
        let (key, id) = &rows[0];
        let (reader, pg) = (BenchStore::default(), PgHandoffStore::new());
        let mut tx = TestTx::begin(&pool).await.unwrap();
        let pid = tx
            .fetch_i64("SELECT pg_backend_pid()::bigint", &[])
            .await
            .unwrap()
            .unwrap();
        let pid = i32::try_from(pid).unwrap();

        let row = reader.read_row(&mut tx, *id).await.unwrap().unwrap();
        assert_eq!(row.claim_key.as_deref(), Some(key.as_str()));
        pg.share_claim(&mut tx, key).await.unwrap();
        let claim = rel_modes(&mut mon, pid, "msg_claim").await;
        let outbox = rel_modes(&mut mon, pid, "outbox").await;
        println!(
            "{}",
            pg_locks_block(&mut mon, "forward_after_share_claim", &[pid]).await
        );
        assert!(claim.iter().any(|m| m == "RowShareLock"), "{claim:?}");
        assert!(
            !outbox
                .iter()
                .any(|m| m == "RowShareLock" || m == "RowExclusiveLock"),
            "outbox locked before msg_claim: {outbox:?}"
        );

        assert!(pg.lock_new(&mut tx, *id).await.unwrap());
        let claim = rel_modes(&mut mon, pid, "msg_claim").await;
        let outbox = rel_modes(&mut mon, pid, "outbox").await;
        println!(
            "{}",
            pg_locks_block(&mut mon, "forward_after_lock_new", &[pid]).await
        );
        assert!(claim.iter().any(|m| m == "RowShareLock"), "{claim:?}");
        assert!(outbox.iter().any(|m| m == "RowShareLock"), "{outbox:?}");
        tx.commit().await.unwrap();
    })
    .await;
}

/// (b) `KEYS` handoffs and `KEYS` save-shaped writers per round on shared claim keys, `ROUNDS`
/// rounds: no `40P01`, no `55P03`; each txn commits or the handoff is `Skipped`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL 16: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn lock_order_forward_contention() {
    run("lo_forward_contention", |db| async move {
        let pool = db.app_pool(2 * KEYS as u32 + 2).await;
        let mut su = db.su().await;
        open_gate(&pool, 2).await;
        let mut mon = db.su().await;
        let (handoff, store) = handoff(&pool, TestLedger::never()).await;
        let handoff = Arc::new(handoff);
        let queue = Arc::new(Queue::new(
            Arc::new(PgOutboxStore::new(pool.clone())),
            clock(&pool).await,
            Arc::new(NoJitter),
        ));
        let first = seed_rows(&mut su, "ct-", KEYS as i64).await;
        let (mut handed, mut skipped, mut writes) = (0, 0, 0);
        let (mut deadlocks, mut lock_timeouts, mut other) = (0, 0, Vec::new());
        for round in 0..ROUNDS {
            let mut rows = Vec::with_capacity(KEYS);
            for (key, id) in &first {
                let id = if round == 0 {
                    *id
                } else {
                    seed_row(&mut su, key).await
                };
                rows.push((key.clone(), id));
            }
            // Even rounds start all eight together. Odd rounds hold the handoffs after their gate
            // read (msg_claim FOR SHARE and the outbox row FOR UPDATE held) until every writer
            // waits on a lock, so the writer-behind-handoff order is driven too.
            let held = round % 2 == 1;
            let start = (!held).then(|| Arc::new(Barrier::new(2 * KEYS)));
            let ctl = held.then(|| {
                let (p, ctl) = pause();
                store.arm(p);
                ctl
            });
            let mut handoffs = Vec::new();
            for (_, id) in &rows {
                let (h, b, id) = (Arc::clone(&handoff), start.clone(), *id);
                handoffs.push(tokio::spawn(async move {
                    if let Some(b) = b {
                        b.wait().await;
                    }
                    h.handoff(id).await
                }));
            }
            let mut ctl = ctl;
            if let Some(ctl) = ctl.as_mut() {
                for _ in 0..KEYS {
                    let _ = timeout(STEP, ctl.arrived.recv()).await;
                }
            }
            let mut writers = Vec::new();
            for (key, id) in rows {
                let (q, b, p) = (Arc::clone(&queue), start.clone(), pool.clone());
                writers.push(tokio::spawn(async move {
                    if let Some(b) = b {
                        b.wait().await;
                    }
                    let mut tx = TestTx::begin(&p).await?;
                    tx.execute(SAVE_CLAIM, &[Param::Text(key.into())]).await?;
                    q.holding_done(&mut tx, id).await?;
                    tx.commit().await
                }));
            }
            if let Some(ctl) = ctl {
                while lock_waiters(&mut mon).await < KEYS as i64
                    && !writers.iter().all(|w| w.is_finished())
                {
                    tokio::task::yield_now().await;
                }
                store.disarm();
                let _ = ctl.release.send(true);
            }
            for task in handoffs {
                match task.await.unwrap() {
                    Ok(HandoffOutcome::Handed(_)) => handed += 1,
                    Ok(HandoffOutcome::Skipped) => skipped += 1,
                    Ok(o) => other.push(format!("{o:?}")),
                    Err(e) => match sqlstate(&e) {
                        Some("40P01") => deadlocks += 1,
                        Some("55P03") => lock_timeouts += 1,
                        _ => other.push(format!("{e:?}")),
                    },
                }
            }
            for task in writers {
                match task.await.unwrap() {
                    Ok(()) => writes += 1,
                    Err(e) => match sqlstate(&e) {
                        Some("40P01") => deadlocks += 1,
                        Some("55P03") => lock_timeouts += 1,
                        _ => other.push(format!("{e:?}")),
                    },
                }
            }
        }
        let txns = ROUNDS * 2 * KEYS;
        println!(
            "CR194-RESULT {{\"name\":\"lock_order_forward\",\"workers\":{},\"txns\":{txns},\
             \"handed\":{handed},\"skipped\":{skipped},\"writes_committed\":{writes},\
             \"deadlocks\":{deadlocks},\"lock_timeouts\":{lock_timeouts},\"other_errors\":{}}}",
            2 * KEYS,
            other.len()
        );
        assert!(txns >= 200);
        assert_eq!((deadlocks, lock_timeouts), (0, 0));
        assert!(other.is_empty(), "{other:?}");
        assert_eq!(handed + skipped + writes, txns);
    })
    .await;
}

/// SQLSTATE of a failed step, `""` when it is not a database error.
fn code(e: &sqlx::Error) -> String {
    match e {
        sqlx::Error::Database(db) => db.code().map(|c| c.into_owned()).unwrap_or_default(),
        _ => String::new(),
    }
}

/// Begins a txn with `lock_timeout` 1 s and sends its backend pid.
async fn begin(pool: &PgPool, pid: oneshot::Sender<i32>) -> Transaction<'static, Postgres> {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SET LOCAL lock_timeout = '1s'")
        .execute(&mut *tx)
        .await
        .unwrap();
    let me: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    let _ = pid.send(me);
    tx
}

/// (c) Outbox FOR UPDATE then `msg_claim` FOR SHARE, raced against a save-shaped writer with both
/// first locks held before either asks for its second: the pair never both commits.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL 16: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn lock_order_inverted() {
    run("lo_inverted", |db| async move {
        let pool = db.app_pool(2).await;
        let mut su = db.su().await;
        let mut mon = db.su().await;
        let (mut deadlocks, mut lock_timeouts, mut both, mut conflicts) = (0, 0, 0, 0);
        let mut other = Vec::new();
        let mut snapshot = None;
        for n in 0..INVERTED_RUNS {
            let rows = seed_rows(&mut su, &format!("inv-{n}-"), 1).await;
            let (key, id) = rows[0].clone();
            let step = Arc::new(Barrier::new(2));
            let (a_pid, a_rx) = oneshot::channel();
            let (b_pid, b_rx) = oneshot::channel();
            let inverted = {
                let (p, step, key) = (pool.clone(), Arc::clone(&step), key.clone());
                tokio::spawn(async move {
                    let mut tx = begin(&p, a_pid).await;
                    let first = sqlx::query(LOCK_OUTBOX)
                        .bind(id.get())
                        .execute(&mut *tx)
                        .await;
                    step.wait().await;
                    first?;
                    sqlx::query(SHARE_CLAIM).bind(key).execute(&mut *tx).await?;
                    tx.commit().await
                })
            };
            let writer = {
                let (p, step) = (pool.clone(), Arc::clone(&step));
                tokio::spawn(async move {
                    let mut tx = begin(&p, b_pid).await;
                    let first = sqlx::query(SAVE_CLAIM).bind(key).execute(&mut *tx).await;
                    step.wait().await;
                    first?;
                    sqlx::query(SAVE_DONE)
                        .bind(id.get())
                        .execute(&mut *tx)
                        .await?;
                    tx.commit().await
                })
            };
            let pids = [a_rx.await.unwrap(), b_rx.await.unwrap()];
            if snapshot.is_none() {
                while !inverted.is_finished() && !writer.is_finished() {
                    if waits_on_lock(&mut mon, pids[0]).await
                        && waits_on_lock(&mut mon, pids[1]).await
                    {
                        snapshot = Some(pg_locks_block(&mut mon, "inverted_race", &pids).await);
                        break;
                    }
                    tokio::task::yield_now().await;
                }
            }
            let outcomes = [inverted.await.unwrap(), writer.await.unwrap()];
            let mut conflict = false;
            for res in &outcomes {
                if let Err(e) = res {
                    match code(e).as_str() {
                        "40P01" => deadlocks += 1,
                        "55P03" => lock_timeouts += 1,
                        c => other.push(format!("run {n}: {c} {e}")),
                    }
                    conflict |= matches!(code(e).as_str(), "40P01" | "55P03");
                }
            }
            if outcomes.iter().all(Result::is_ok) {
                both += 1;
            }
            if conflict {
                conflicts += 1;
            } else {
                other.push(format!("run {n}: no 40P01 / 55P03: {outcomes:?}"));
            }
        }
        if let Some(block) = &snapshot {
            println!("{block}");
        }
        println!(
            "CR194-RESULT {{\"name\":\"lock_order_inverted\",\"runs\":{INVERTED_RUNS},\
             \"conflicts\":{conflicts},\"deadlocks\":{deadlocks},\"lock_timeouts\":{lock_timeouts},\
             \"both_committed\":{both},\"other_errors\":{}}}",
            other.len()
        );
        assert!(
            snapshot.is_some(),
            "no pg_locks snapshot with both backends waiting"
        );
        assert_eq!((conflicts, both), (INVERTED_RUNS, 0));
        assert!(other.is_empty(), "{other:?}");
    })
    .await;
}
