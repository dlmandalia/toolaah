//! The three M21 p99 budgets (04-lld/06-delta-v032-budgets.md §1, §2): `t5_t6` (enqueue COMMIT to
//! the worker's batch, cap 50 ms), `t6_release` (one gated `Handoff::handoff`, acquire to COMMIT,
//! cap 55 ms) and `gate_close_20` (the gate close txn with 20 handoffs holding the gate FOR SHARE,
//! cap 100 ms). Each takes `WARMUP` untimed then `TIMED` timed samples and prints one
//! `CR194-RESULT` line.

use std::sync::Arc;
use std::time::{Duration, Instant};

use sqlx::Row;
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;
use toolaah_clock::Clock;
use toolaah_outbox::handoff::HandoffOutcome;
use toolaah_outbox::pg::PgOutboxStore;
use toolaah_outbox::queue::Queue;
use toolaah_ports::{Error, Outbox, OutboxKind};
use toolaah_types::OutboxId;

use crate::harness::{run, waits_on_lock};
use crate::stack::{
    NoJitter, TestLedger, TestTx, clock, handoff, open_gate, pause, payload, row_state, seed_rows,
};

const WARMUP: usize = 20;
const TIMED: usize = 200;
/// Handoffs holding the gate FOR SHARE when the close starts.
const IN_FLIGHT: usize = 20;
/// Longest wait for one step of a sample before it counts as a failure.
const STEP: Duration = Duration::from_secs(5);

/// The gate close statements of `toolaah-core-bin/src/deps_prod.rs` (`CURRENT_VERSION`, `INSERT`).
const CURRENT_VERSION: &str =
    "SELECT ver::bigint FROM setting WHERE key = $1 ORDER BY ver DESC LIMIT 1 FOR UPDATE";
const INSERT: &str = "INSERT INTO setting (key, ver, value, set_by, set_at) \
     VALUES ($1, $2::int, $3::jsonb, $4, timestamptz 'epoch' + $5 * interval '1 microsecond')";

/// Monotonic stamp for the timed spans.
// The bench measures real elapsed time; this is the one place it lifts the root clippy.toml time
// ban, as `toolaah_clock::SystemClock::new` does for the product.
#[allow(clippy::disallowed_methods)]
fn now() -> Instant {
    Instant::now()
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// Nearest rank: the value at rank `ceil(p / 100 * n)` of `sorted` (0 when empty).
fn pct(sorted: &[f64], p: usize) -> f64 {
    let rank = (p * sorted.len()).div_ceil(100).max(1);
    sorted.get(rank - 1).copied().unwrap_or(0.0)
}

/// One budget's samples.
struct Budget {
    name: &'static str,
    cap_ms: u32,
    span: &'static str,
    times: Vec<f64>,
    n: usize,
    failures: usize,
}

impl Budget {
    fn new(name: &'static str, cap_ms: u32, span: &'static str) -> Budget {
        Budget {
            name,
            cap_ms,
            span,
            times: Vec::with_capacity(TIMED),
            n: 0,
            failures: 0,
        }
    }

    /// Sample `i`, its span when it ran to the end (`None` when a step returned an error) and
    /// whether it gave the expected outcome. Warm-up samples are not timed, but a failed one still
    /// counts as a failure. A timed span is kept even when the outcome was wrong, so the
    /// percentiles are those of every measured span.
    fn record(&mut self, i: usize, elapsed: Option<Duration>, ok: bool) {
        if !ok || elapsed.is_none() {
            self.failures += 1;
        }
        if i < WARMUP {
            return;
        }
        self.n += 1;
        if let Some(d) = elapsed {
            self.times.push(ms(d));
        }
    }

    /// Prints the `CR194-RESULT` line, then fails on any failure or a p99 over the cap.
    fn finish(mut self) {
        self.times.sort_by(f64::total_cmp);
        let (p50, p95, p99) = (
            pct(&self.times, 50),
            pct(&self.times, 95),
            pct(&self.times, 99),
        );
        let max = self.times.last().copied().unwrap_or(0.0);
        let pass = self.failures == 0 && p99 <= f64::from(self.cap_ms);
        println!(
            "CR194-RESULT {{\"name\":\"{}\",\"n\":{},\"p50_ms\":{p50:.2},\"p95_ms\":{p95:.2},\
             \"p99_ms\":{p99:.2},\"max_ms\":{max:.2},\"failures\":{},\"cap_ms\":{},\"pass\":{pass},\
             \"span\":{}}}",
            self.name,
            self.n,
            self.failures,
            self.cap_ms,
            serde_json::Value::from(self.span)
        );
        assert!(self.n >= TIMED, "{}: {} timed samples", self.name, self.n);
        assert_eq!(self.failures, 0, "{}: failed samples", self.name);
        assert!(
            p99 <= f64::from(self.cap_ms),
            "{}: p99 {p99:.2} ms over the {} ms cap",
            self.name,
            self.cap_ms
        );
    }
}

/// t5 -> t6: from the enqueue COMMIT returning to `Queue::next_batch` returning a batch with the row.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL 16: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn t5_t6() {
    run("t5_t6", |db| async move {
        let pool2 = db.app_pool(2).await;
        let enq = db.app_pool(1).await;
        let queue = Arc::new(Queue::new(
            Arc::new(PgOutboxStore::new(pool2)),
            clock(&enq).await,
            Arc::new(NoJitter),
        ));
        let (batches, mut got) =
            mpsc::unbounded_channel::<Result<(Instant, Vec<OutboxId>), Error>>();
        let worker = {
            let queue = Arc::clone(&queue);
            tokio::spawn(async move {
                let mut batch = Vec::new();
                loop {
                    let res = queue.next_batch(&mut batch).await;
                    let at = now();
                    let msg = res.map(|()| (at, batch.iter().map(|r| r.id).collect()));
                    if batches.send(msg).is_err() {
                        break;
                    }
                }
            })
        };
        let mut budget = Budget::new(
            "t5_t6",
            50,
            "enqueue COMMIT return -> Queue::notifier().notify_one() -> worker Queue::next_batch \
             returns a batch holding the row (expire_leases txn, claim txn on the 2-connection \
             PgOutboxStore pool)",
        );
        for i in 0..WARMUP + TIMED {
            let mut tx = TestTx::begin(&enq).await.unwrap();
            let staged = queue
                .enqueue(&mut tx, OutboxKind::WaFile, payload(&format!("t5-{i}")))
                .await;
            let Ok(id) = staged else {
                budget.record(i, None, false);
                continue;
            };
            let committed = tx.commit().await;
            let t0 = now();
            queue.notifier().notify_one();
            if committed.is_err() {
                budget.record(i, None, false);
                continue;
            }
            let seen = timeout(STEP, async {
                loop {
                    match got.recv().await {
                        Some(Ok((at, ids))) if ids.contains(&id) => return Some(at),
                        Some(Ok(_)) => {}
                        Some(Err(_)) | None => return None,
                    }
                }
            })
            .await
            .ok()
            .flatten();
            let done = queue.complete(id).await.is_ok();
            match seen {
                Some(at) => budget.record(i, Some(at - t0), done),
                None => budget.record(i, None, false),
            }
        }
        worker.abort();
        budget.finish();
    })
    .await;
}

/// t6 -> release: one gated `Handoff::handoff` from the call to its return (acquire to COMMIT).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL 16: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn t6_release() {
    run("t6_release", |db| async move {
        let pool = db.app_pool(2).await;
        let app = db.app_pool(1).await;
        let rows = seed_rows(&mut db.su().await, "t6-", (WARMUP + TIMED) as i64).await;
        let (handoff, _) = handoff(&pool, TestLedger::never()).await;
        let mut budget = Budget::new(
            "t6_release",
            55,
            "Handoff::handoff(id): Db::tx acquire from the 2-connection pool + SET LOCAL \
             lock_timeout, read_row, msg_claim FOR SHARE, outbox FOR UPDATE SKIP LOCKED, \
             allowlist_version, classify, SET dest_class, outbound_gate FOR SHARE + GATE_OPEN, \
             SET CLAIMED, COMMIT",
        );
        let mut ver = 1;
        for (i, (_, id)) in rows.iter().enumerate() {
            ver += 1;
            open_gate(&app, ver).await;
            let t0 = now();
            let res = handoff.handoff(*id).await;
            let elapsed = now() - t0;
            let handed = matches!(&res, Ok(HandoffOutcome::Handed(g))
                if g.outbox_id() == *id && g.gate_version() == Some(ver));
            let stored = row_state(&app, *id).await == ("CLAIMED".to_owned(), Some(ver));
            budget.record(i, Some(elapsed), handed && stored);
        }
        budget.finish();
    })
    .await;
}

/// Gate close with `IN_FLIGHT` handoffs holding the gate FOR SHARE: the close txn from its first
/// statement to its COMMIT return. Asserts per sample that no handoff whose COMMIT is after the close
/// COMMIT is `CLAIMED` with the pre-close `gate_version` (04-lld/06-delta-v032-txn.md).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL 16: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn gate_close_20() {
    run("gate_close_20", |db| async move {
        let pool = db.app_pool(IN_FLIGHT as u32 + 2).await;
        let app = db.app_pool(1).await;
        let closer = db.app_pool(1).await;
        let track: String = sqlx::query_scalar("SELECT current_setting('track_commit_timestamp')")
            .fetch_one(&app)
            .await
            .unwrap();
        assert_eq!(
            track, "on",
            "gate_close_20 needs track_commit_timestamp=on on the server (commit order of the \
             handoffs against the close); start PostgreSQL with -c track_commit_timestamp=on"
        );
        let per = IN_FLIGHT + 1;
        let rows = seed_rows(&mut db.su().await, "gc-", ((WARMUP + TIMED) * per) as i64).await;
        let mut mon = db.su().await;
        let (handoff, store) = handoff(&pool, TestLedger::holds_ok()).await;
        let handoff = Arc::new(handoff);
        let set_at = clock(&app).await;
        let mut budget = Budget::new(
            "gate_close_20",
            100,
            "close txn on its own toolaah_app connection: BEGIN, deps_prod CURRENT_VERSION \
             (outbound_gate ... FOR UPDATE, waits for the 20 FOR SHARE holders to commit), \
             INSERT ver+1 {\"state\":\"CLOSED\"}, COMMIT",
        );
        let (mut late_claimed, mut late_held, mut after_close, mut violations) = (0, 0, 0, 0);
        let mut ver = 1;
        for i in 0..WARMUP + TIMED {
            ver += 1;
            open_gate(&app, ver).await;
            let chunk = &rows[i * per..(i + 1) * per];
            let ids: Vec<i64> = chunk.iter().map(|(_, id)| id.get()).collect();
            let (p, mut ctl) = pause();
            store.arm(p);
            let held: Vec<_> = chunk[..IN_FLIGHT]
                .iter()
                .map(|(_, id)| {
                    let (h, id) = (Arc::clone(&handoff), *id);
                    tokio::spawn(async move { h.handoff(id).await })
                })
                .collect();
            let mut arrived = 0;
            while arrived < IN_FLIGHT
                && timeout(STEP, ctl.arrived.recv())
                    .await
                    .ok()
                    .flatten()
                    .is_some()
            {
                arrived += 1;
            }
            let (pid_tx, pid_rx) = oneshot::channel();
            let mut conn = closer.acquire().await.unwrap();
            let close_ver = ver + 1;
            let at = set_at.now_utc().unix_micros();
            let close = tokio::spawn(async move {
                let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
                    .fetch_one(&mut *conn)
                    .await
                    .unwrap();
                let _ = pid_tx.send(pid);
                let t0 = now();
                let mut tx = sqlx::Connection::begin(&mut *conn).await?;
                let cur: i64 = sqlx::query_scalar(CURRENT_VERSION)
                    .bind("outbound_gate")
                    .fetch_one(&mut *tx)
                    .await?;
                sqlx::query(INSERT)
                    .bind("outbound_gate")
                    .bind(close_ver)
                    .bind(format!(
                        "{{\"state\":\"CLOSED\",\"gate_version\":{close_ver}}}"
                    ))
                    .bind("cr194")
                    .bind(at)
                    .execute(&mut *tx)
                    .await?;
                tx.commit().await?;
                Ok::<_, sqlx::Error>((now() - t0, cur))
            });
            let pid = pid_rx.await.unwrap();
            while !close.is_finished() && !waits_on_lock(&mut mon, pid).await {
                tokio::task::yield_now().await;
            }
            store.disarm();
            let _ = ctl.release.send(true);
            let late_id = chunk[IN_FLIGHT].1;
            let late = {
                let h = Arc::clone(&handoff);
                tokio::spawn(async move { h.handoff(late_id).await })
            };
            let closed = close.await.unwrap();
            let mut ok = arrived == IN_FLIGHT;
            for (task, (_, id)) in held.into_iter().zip(chunk) {
                let res = task.await.unwrap();
                ok &= matches!(&res, Ok(HandoffOutcome::Handed(g))
                    if g.outbox_id() == *id && g.gate_version() == Some(ver));
            }
            match late.await.unwrap() {
                Ok(HandoffOutcome::Handed(g)) if g.gate_version() == Some(ver) => late_claimed += 1,
                Ok(HandoffOutcome::Held) => late_held += 1,
                _ => ok = false,
            }
            let check = sqlx::query(
                "SELECT count(*) FILTER (WHERE pg_xact_commit_timestamp(o.xmin) > c.ts), \
                 count(*) FILTER (WHERE pg_xact_commit_timestamp(o.xmin) > c.ts \
                   AND o.state = 'CLAIMED' AND o.gate_version = $2), \
                 count(*) FILTER (WHERE c.ts IS NULL OR pg_xact_commit_timestamp(o.xmin) IS NULL) \
                 FROM outbox o, (SELECT pg_xact_commit_timestamp(xmin) AS ts FROM setting \
                   WHERE key = 'outbound_gate' AND ver = $3) c \
                 WHERE o.id = ANY($1)",
            )
            .bind(&ids)
            .bind(ver)
            .bind(close_ver)
            .fetch_one(&app)
            .await
            .unwrap();
            let (after, bad, unknown): (i64, i64, i64) = (check.get(0), check.get(1), check.get(2));
            after_close += after;
            violations += bad;
            ok &= bad == 0 && unknown == 0;
            match closed {
                Ok((elapsed, cur)) => {
                    budget.record(i, Some(elapsed), ok && cur == i64::from(ver));
                }
                Err(_) => budget.record(i, None, false),
            }
            ver = close_ver;
        }
        println!(
            "CR194-NOTE {{\"name\":\"gate_close_20\",\"late_claimed\":{late_claimed},\
             \"late_held\":{late_held},\"rows_committed_after_close\":{after_close},\
             \"invariant_violations\":{violations}}}"
        );
        budget.finish();
    })
    .await;
}
