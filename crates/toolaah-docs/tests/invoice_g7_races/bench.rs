//! CR-198 invoice benches (09-delta-v048-budgets.md §1): ingest, first-CURRENT, confirm/supersede
//! and confirm with one DN adjusted, each `n` times on one `toolaah_app` connection, sequentially.
//! Each iteration gets fresh fixtures, seeded on the owner outside the timed region; a timing is
//! BEGIN through COMMIT returning (std `Instant`). Percentiles are nearest-rank. A p99 over its
//! budget is reported, never a failure; an error or `n < 200` fails. This is a local PostgreSQL 16
//! measurement, not the G-VPS gate (ops/bench/invoice/README.md).

// A wall-clock latency measurement, not domain time.
#![allow(clippy::disallowed_methods)]

use std::time::{Duration, Instant};

use sqlx::PgConnection;

use crate::flow::{self, Confirm, Ctx, FirstCurrent};
use crate::harness::{received, run, scalar, seed_issuer};

const N_VAR: &str = "CR198_BENCH_N";
const MIN_N: usize = 200;

/// `CR198_BENCH_N`, default 200; below 200 or not a number is rejected.
fn bench_n() -> usize {
    let n = match std::env::var(N_VAR) {
        Ok(v) if !v.is_empty() => v
            .parse::<usize>()
            .unwrap_or_else(|_| panic!("{N_VAR}={v:?} is not a number")),
        _ => MIN_N,
    };
    assert!(n >= MIN_N, "{N_VAR}={n}: n must be >= {MIN_N}");
    n
}

struct Op {
    name: &'static str,
    budget_p99_ms: u32,
    cap_p99_ms: Option<u32>,
    times: Vec<Duration>,
    errors: usize,
}

impl Op {
    fn new(name: &'static str, budget_p99_ms: u32, cap_p99_ms: Option<u32>) -> Op {
        Op {
            name,
            budget_p99_ms,
            cap_p99_ms,
            times: Vec::new(),
            errors: 0,
        }
    }

    fn record(&mut self, i: usize, took: Duration, ok: Result<(), String>) {
        match ok {
            Ok(()) => self.times.push(took),
            Err(e) => {
                self.errors += 1;
                // Every error is counted; the first few are printed in full.
                if self.errors <= 3 {
                    eprintln!("CR198_BENCH {} iteration {i} error: {e}", self.name);
                }
            }
        }
    }

    fn ms(d: Duration) -> f64 {
        d.as_secs_f64() * 1000.0
    }

    /// Nearest-rank percentile `p` of the sorted timings, in ms; `null` with no timing.
    fn pct(sorted: &[Duration], p: usize) -> String {
        let rank = (p * sorted.len()).div_ceil(100).max(1);
        sorted
            .get(rank - 1)
            .map_or("null".to_owned(), |d| format!("{:.3}", Op::ms(*d)))
    }

    /// `(json, p99 in ms)`.
    fn json(&self, n: usize) -> (String, Option<f64>) {
        let mut sorted = self.times.clone();
        sorted.sort_unstable();
        let p99 = Op::pct(&sorted, 99);
        let max = Op::pct(&sorted, 100);
        let cap = self.cap_p99_ms.map_or("null".to_owned(), |c| c.to_string());
        (
            format!(
                r#""{}":{{"n":{n},"errors":{},"p50_ms":{},"p95_ms":{},"p99_ms":{p99},"max_ms":{max},"budget_p99_ms":{},"cap_p99_ms":{cap}}}"#,
                self.name,
                self.errors,
                Op::pct(&sorted, 50),
                Op::pct(&sorted, 95),
                self.budget_p99_ms
            ),
            p99.parse().ok(),
        )
    }
}

fn expect<T: std::fmt::Debug>(
    out: Result<T, String>,
    ok: impl Fn(&T) -> bool,
) -> Result<(), String> {
    match out {
        Ok(v) if ok(&v) => Ok(()),
        Ok(v) => Err(format!("unexpected outcome {v:?}")),
        Err(e) => Err(e),
    }
}

/// `confirm`, or with `dn` `confirm_dn_adjust` (one ISSUED DN on the old invoice per iteration).
async fn confirm_op(
    su: &mut PgConnection,
    app: &mut PgConnection,
    n: usize,
    trade: i64,
    dn: bool,
) -> Op {
    let (mut op, tag, party0) = if dn {
        (Op::new("confirm_dn_adjust", 85, Some(150)), "BD", 40_000)
    } else {
        (Op::new("confirm", 85, Some(150)), "BC", 30_000)
    };
    for i in 0..n {
        let party = party0 + i64::try_from(i).unwrap();
        let (pair, note) = flow::seed_pair(su, &format!("{tag}-{i}"), party, trade, dn).await;
        let start = Instant::now();
        let out = flow::confirm(app, &mut Ctx::default(), &pair).await;
        let took = start.elapsed();
        let mut ok = expect(out, |o| matches!(o, Confirm::Confirmed { .. }));
        if let (Ok(()), Some(note)) = (&ok, note) {
            let adjusted = scalar(
                su,
                &format!(
                    "select count(*) from note where id = {note} and status = 'ADJUSTED' \
                     and adjusted_in_invoice_id = {}",
                    pair.new
                ),
            )
            .await;
            if adjusted != 1 {
                ok = Err(format!("DN {note} not ADJUSTED"));
            }
        }
        op.record(i, took, ok);
    }
    op
}

#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn bench_invoice_txns() {
    let n = bench_n();
    run("bench", move |db| async move {
        let mut su = db.su().await;
        seed_issuer(&mut su).await;
        let trade = flow::seed_trade(&mut su).await;
        let mut app = db.app().await;
        let pg_version: String = sqlx::query_scalar("show server_version")
            .fetch_one(&mut app)
            .await
            .unwrap();

        let mut ingest = Op::new("ingest", 60, None);
        for i in 0..n {
            let party = 10_000 + i64::try_from(i).unwrap();
            let no = format!("ING-{i}");
            let start = Instant::now();
            let out = flow::ingest(&mut app, &mut Ctx::default(), &no, party, trade).await;
            ingest.record(i, start.elapsed(), out.map(|_| ()));
        }

        let mut first = Op::new("first_current", 70, Some(150));
        for i in 0..n {
            let party = 20_000 + i64::try_from(i).unwrap();
            let id = received(&mut su, &format!("FC-{i}"), Some(party), Some(trade), None).await;
            let start = Instant::now();
            let out = flow::first_current(&mut app, &mut Ctx::default(), id, 1).await;
            let took = start.elapsed();
            first.record(i, took, expect(out, |o| *o == FirstCurrent::Won));
        }

        let confirm = confirm_op(&mut su, &mut app, n, trade, false).await;
        let confirm_dn = confirm_op(&mut su, &mut app, n, trade, true).await;

        let ops = [&ingest, &first, &confirm, &confirm_dn];
        let mut parts = vec![format!(r#""pg_version":"{pg_version}""#)];
        for op in ops {
            let (json, p99) = op.json(n);
            parts.push(json);
            if let Some(p99) = p99
                && p99 > f64::from(op.budget_p99_ms)
            {
                println!(
                    "CR198_BENCH over budget: {} p99 {p99:.3} ms > {} ms",
                    op.name, op.budget_p99_ms
                );
            }
        }
        println!("CR198_BENCH_JSON {{{}}}", parts.join(","));
        for op in ops {
            assert_eq!(op.errors, 0, "{}: errors", op.name);
            assert!(
                op.times.len() >= MIN_N,
                "{}: n = {}",
                op.name,
                op.times.len()
            );
        }
    })
    .await;
}
