//! CR-174 (D-654): U3.02b W2/W3 mock evidence under Indrajit's G7 ruling of
//! 17-12. Holdout lane (ADR-024). This is not the real-clock U3.02b run.
//!
//! # Ruling (G7, U3.02b, 17-12)
//! - W1: Codex cloud and Qwen local ship OFF by default in this release.
//! - W2: our own overhead, measured with the U3.01 mock AI, n >= 200,
//!   p50/p99 of adapter + queue + render time, provider time excluded.
//! - W3: a mock slow provider (30 s delay and a hang): the UI/input path
//!   never blocks, the timeout fires within budget, no leak over 200 runs.
//! - W4: turning either path ON later needs a real-clock U3.02b run
//!   (n >= 200, p50/p99, cold + warm) and Indrajit's sign-off. That run is
//!   still owed; `U3_02b_evidence_summary_json_complete` in `tests.rs` is its
//!   gate and stays red. This module writes `w2w3-summary.json`, never
//!   `summary.json`.
//!
//! W1 and W4 are out of scope here; this module covers W2 and W3.
//!
//! # Why only t3 and t4
//! Core has no AI fallback on this base: `crates/toolaah-wa-flow/src/
//! inbound_flow/mod.rs` says "Not implemented yet: the AI fallback". A WA
//! message never reaches the adapter, so the driver calls the adapter's
//! `POST /v1/extract` directly (as CR-171 did). t3 = host time just before
//! the request is sent, t4 = host time after the full reply is read.
//! t0..t2 and t5..t7 (core render included) are not measurable and are
//! reported as such, never invented.
//!
//! # Clocks
//! All real time. The host side reads `replay::timing::Stopwatch` (the sanctioned
//! `toolaah-clock` `SystemClock` source under the clippy time ban), one
//! process-wide instance. The adapter binary also runs on `SystemClock`, so
//! a fixture `delay_ms` is a real sleep, and the attempt `ms` and `queue_ms`
//! it reports are real milliseconds.
//!
//! # W2 overhead
//! overhead_us = (t4 - t3) - provider_us, with
//! provider_us = (attempts[0].ms - queue_ms) * 1000. Provider time is the
//! adapter-reported step time with the permit wait removed; the queue stays
//! in our overhead. Whole-ms truncation of `ms` can only overstate our
//! overhead (by < 1 ms). A sample is complete only when the reply is HTTP
//! 200, `status` `ok`, exactly one attempt `mock`/`ok`, integer `ms` and
//! `queue_ms` with `queue_ms <= ms`, and the overhead is not negative.
//! Anything else is a counted failure (seq + reason) and stays out of the
//! statistics. Percentiles are the nearest-rank `replay::timing::percentile`.
//!
//! # Budgets (each constant below cites its row)
//! - Overhead: `04-lld/01-budgets-edge.md` row M29 "own overhead" of
//!   `/v1/extract`: p50 2 ms, p99 10 ms, max 50 ms.
//! - W3 timeout: the request's `cloud_window_ms` 5450 (M29 cloud window cap
//!   5.45 s) to 5450 + the M29 50 ms max = 5500 ms of host wall time. The
//!   lower bound proves the 30 s and hang fixtures were really waited on.
//! - W3 probes: a `mock:ok` extract on the same adapter <= 50 ms (M29 max);
//!   core `GET /healthz` <= 2500 ms (`04-lld/02-w2-wiring.md` row U2.09 max).
//! - Run wall time (W2 + both W3 cases) <= 1 h (`04-lld/03-w3.md` §5 row
//!   U3.02b cap, [`WALL_CAP_MS`]).
//!
//! # Leak tolerance (fixed before the run)
//! Measured on the W3 container `toolaah-cr174-w3-adapter` (PID 1 is the
//! adapter): `VmRSS` and `Threads` from `/proc/1/status`, the process count
//! from `docker top`. Baseline after one `mock:ok` warm-up; again after the
//! 200 runs and a 15 s settle (longer than the async runtime's 10 s
//! blocking-pool idle timeout). Pass: processes equal to baseline, threads <= baseline + 2,
//! RSS <= baseline + 16 384 KiB (a quarter of M29's 64 MB Rust-side memory).
//! The adapter exposes no task count, so two concurrent `mock:ok` calls must
//! then both answer `ok` with `queue_ms` 0 and no `busy` attempt: a leaked
//! task holding a cloud permit would show there.
//!
//! CR-190 (D-670) settle-stable process reading:
//! - Reading order: every reading runs `docker top` first and only then
//!   `docker exec ... cat /proc/1/status`. With the old order (exec, then
//!   top) `docker top` could still list the exec'd `cat` before it was
//!   reaped, so the reader could count itself.
//! - After the 200 runs the process count is read 13 times,
//!   [`leak_reading_offsets`]: [`LEAK_SETTLE`] (15 s) after the last run,
//!   then every [`LEAK_READING_EVERY`] (5 s) up to and including
//!   [`LEAK_SETTLE`] + [`LEAK_STABLE_WINDOW`] (75 s). All 13 are always
//!   taken and each prints its full `docker top` rows (PID, PPID, CMD).
//! - Pass rule for processes: at least [`LEAK_STABLE_READINGS`] readings and
//!   the last 3 all equal to the baseline ([`settle_process_violations`]
//!   plus [`leak_violations`] with `after.processes` = the 75 s count). A
//!   count below the baseline is never "equal". No count tolerance, no row
//!   filter.
//! - Threads and RSS are still read once, at the 15 s reading, with the same
//!   tolerances as before.
//! - The runner for this rule is `evidence/CR-190/run.sh` (a copy of
//!   `evidence/CR-174/run.sh`, scratch project `toolaah-cr190`).
//!
//! # Live run
//! `bash evidence/CR-190/run.sh` from the worktree (CR-190; the CR-174
//! runner is the same apart from its project name and output dir). Under
//! `flock /home/dipen/.toolaah-factory/live-u322.lock` it runs
//! `bash tests/stack-secrets.sh` and `bash deploy/images/test/build.sh`,
//! temporarily renames the compose project to `toolaah-cr174` and drops the
//! `127.0.0.1:55432` publish, runs
//! `docker compose -p toolaah-cr174 -f compose.test.yml --profile full up -d --wait`,
//! starts the W3 adapter on 127.0.0.1:18084 with `tests/e2e/latency/ai/fixtures`
//! mounted at `/etc/toolaah/cr174-fixtures`, then
//! `cargo test -p toolaah-e2e latency::ai::w2w3 -- --ignored --test-threads=1 --nocapture`.
//! The EXIT trap removes the W3 container, runs `down -v` (that project
//! only) and `git checkout -- compose.test.yml`.
//!
//! The three live tests and their HTTP/docker driver are in `w2w3/live.rs`.
//! This file and `w2w3_tests.rs` stay pure (no socket, no process), so
//! `tests.rs` `suite_makes_no_network_or_process_calls`, which scans the
//! top level of `latency/ai/`, still holds for them. The live module calls
//! only the scratch stack's `mock` adapter, core `/healthz` and `docker`
//! on the scratch container, never a real cloud or local model (ruling on
//! issue #167).
//!
//! Environment for the live tests: `CR174_COMMIT` (40 hex) and
//! `CR174_IMAGE_DIGESTS` (space or comma separated `sha256:` ids) are needed
//! to render the summary; `CR174_U302B_DIR` names where
//! `w2w3-summary.json` is written, only when the whole run passes.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]

use std::time::Duration;

use serde_json::{json, Value};

use super::{SummaryError, AI_WINDOW_MS, MIN_N, UNIT, WALL_CAP_MS};
use crate::replay::timing::percentile;

// ---------- budgets and fixed settings ----------

/// Overhead p50 limit, µs: `04-lld/01-budgets-edge.md` row M29 "own
/// overhead" p50 2 ms.
pub const OVERHEAD_P50_MAX_US: u64 = 2_000;
/// Overhead p99 limit, µs: `04-lld/01-budgets-edge.md` row M29 p99 10 ms.
pub const OVERHEAD_P99_MAX_US: u64 = 10_000;
/// Overhead max limit, µs: `04-lld/01-budgets-edge.md` row M29 max 50 ms.
pub const OVERHEAD_MAX_US: u64 = 50_000;
/// M29 own-overhead max in ms (`04-lld/01-budgets-edge.md` row M29).
pub const M29_MAX_MS: u64 = 50;
/// Request `cloud_window_ms`: the M29 cloud window cap 5.45 s
/// (`04-lld/01-budgets-edge.md` row M29; same as [`AI_WINDOW_MS`]).
pub const CLOUD_WINDOW_MS: u64 = AI_WINDOW_MS;
/// Request `local_deadline_ms` (the CR-171 request shape, FR-120 12 s).
pub const LOCAL_DEADLINE_MS: u64 = 12_000;
/// W3 lower bound, ms: the window was really waited on
/// (`04-lld/01-budgets-edge.md` row M29 window 5.45 s).
pub const W3_WALL_MIN_MS: u64 = CLOUD_WINDOW_MS;
/// W3 upper bound, ms: window + M29 own-overhead max 50 ms
/// (`04-lld/01-budgets-edge.md` row M29).
pub const W3_WALL_MAX_MS: u64 = CLOUD_WINDOW_MS + M29_MAX_MS;
/// Adapter probe limit, ms: M29 max (`04-lld/01-budgets-edge.md` row M29).
pub const PROBE_ADAPTER_MAX_MS: u64 = M29_MAX_MS;
/// Core `/healthz` probe limit, ms: `04-lld/02-w2-wiring.md` row U2.09 max
/// 2.5 s.
pub const PROBE_CORE_MAX_MS: u64 = 2_500;
/// Leak tolerance: extra threads allowed after the settle (fixed before the
/// run; CR-174 spec req 8, against M29 in `04-lld/01-budgets-edge.md`).
pub const LEAK_THREADS_TOL: u64 = 2;
/// Leak tolerance: extra RSS allowed, KiB = 16 MiB, a quarter of M29's
/// 64 MB Rust-side memory (`04-lld/01-budgets-edge.md` row M29).
pub const LEAK_RSS_TOL_KIB: u64 = 16_384;
/// Settle before the after-reading: longer than the async runtime's 10 s
/// blocking-pool idle timeout (CR-174 spec req 8).
pub const LEAK_SETTLE: Duration = Duration::from_secs(15);
/// Settle-stable rule (CR-190 spec req 2): the last this many process
/// readings must all equal the baseline.
pub const LEAK_STABLE_READINGS: usize = 3;
/// Settle-stable rule (CR-190 spec req 2): time between two process
/// readings.
pub const LEAK_READING_EVERY: Duration = Duration::from_secs(5);
/// Settle-stable rule (CR-190 spec req 2): length of the reading window,
/// which starts at [`LEAK_SETTLE`] after the last W3 run.
pub const LEAK_STABLE_WINDOW: Duration = Duration::from_secs(60);
/// W2 calls: exactly [`MIN_N`] (`04-lld/03-w3.md` §3, n >= 200).
pub const W2_CALLS: u64 = MIN_N;
/// W3 runs per case (G7 W3: no leak over 200 runs).
pub const W3_RUNS: u64 = 200;
/// HTTP client timeout for a W3 call. Far over the 5.45 s window, so an
/// unenforced deadline shows as a ~30 s answer or a client timeout.
pub const W3_CLIENT_TIMEOUT: Duration = Duration::from_secs(40);
/// HTTP client timeout for W2 calls and probes (the probes are judged on
/// their own wall time, not on this).
pub const CLIENT_TIMEOUT: Duration = Duration::from_secs(10);
/// When the probes start after the slow call is sent.
pub const PROBE_AFTER: Duration = Duration::from_secs(1);
/// The one-off W3 adapter (`evidence/CR-174/run.sh`).
pub const W3_CONTAINER: &str = "toolaah-cr174-w3-adapter";
pub const W3_PORT: u16 = 18_084;
/// The evidence file; never `summary.json` (the real-clock gate's file).
pub const SUMMARY_FILE: &str = "w2w3-summary.json";

/// W3 fixture keys (`fixtures/README.md` gives the recompute command).
pub const DELAY_KEY: &str = "cd1a3dceafa0f13200d837fbcd2b725801b523ec79f8ea8e873c3d9d3528b28c";
pub const HANG_KEY: &str = "10d2ba701de25cca3c1b79edd616b25730b26aeaeb88b53ad5305adf5b2628cf";
/// Canonical inputs of the two W3 fixtures.
pub const DELAY_INPUT: &str = r#"{"text":"CR-174 W3 delay 30s"}"#;
pub const HANG_INPUT: &str = r#"{"text":"CR-174 W3 hang"}"#;

/// `numbers{}` keys of `w2w3-summary.json`, in render order.
pub const W2W3_NUMBER_KEYS: [&str; 18] = [
    "w2_n",
    "w2_failures",
    "w2_overhead_p50_us",
    "w2_overhead_p99_us",
    "w2_overhead_max_us",
    "w2_provider_p50_ms",
    "w2_provider_p99_ms",
    "w3_delay_runs",
    "w3_delay_wall_max_ms",
    "w3_hang_runs",
    "w3_hang_wall_max_ms",
    "w3_probe_adapter_max_ms",
    "w3_probe_core_max_ms",
    "leak_threads_delta",
    "leak_processes_delta",
    "leak_rss_delta_kib",
    "wall_ms",
    "violations",
];

/// `/v1/extract` body: job `wa_intent`, one chain step `provider` with no
/// cap, the 5450 ms cloud window, 12 s local deadline, attempt 1.
pub fn extract_body(input: &Value, provider: &str, claim_key: &str) -> Value {
    json!({
        "job": "wa_intent",
        "prompt_ver": "p1",
        "schema_ver": "v1",
        "input": input,
        "ctx": {},
        "chain": [{"provider": provider, "cap_ms": null}],
        "claim_key": claim_key,
        "attempt_id": 1,
        "cloud_window_ms": CLOUD_WINDOW_MS,
        "local_deadline_ms": LOCAL_DEADLINE_MS,
    })
}

/// µs -> ms, rounded up, so a 5500.001 ms wait is not read as 5500.
pub fn ceil_ms(us: u64) -> u64 {
    us.div_ceil(1_000)
}

// ---------- W2 ----------

/// One complete W2 sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct W2Sample {
    pub seq: u64,
    pub round_trip_us: u64,
    pub provider_us: u64,
    pub overhead_us: u64,
    pub queue_ms: u64,
}

/// A counted failure: listed with its seq and reason, never in the stats.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub seq: u64,
    pub reason: String,
}

fn fail(seq: u64, reason: String) -> Failure {
    Failure { seq, reason }
}

/// Validates one W2 reply (spec req 4) and computes its overhead.
pub fn w2_sample(seq: u64, t3_us: u64, t4_us: u64, http_status: u16, body: &Value) -> Result<W2Sample, Failure> {
    if http_status != 200 {
        return Err(fail(seq, format!("http {http_status}")));
    }
    let round_trip_us = t4_us
        .checked_sub(t3_us)
        .ok_or_else(|| fail(seq, format!("t4 {t4_us} before t3 {t3_us}")))?;
    let status = body.get("status").and_then(Value::as_str).unwrap_or("<missing>");
    if status != "ok" {
        return Err(fail(seq, format!("status {status}")));
    }
    let attempts = body.get("attempts").and_then(Value::as_array);
    let n = attempts.map_or(0, Vec::len);
    let Some(a) = attempts.filter(|a| a.len() == 1).and_then(|a| a.first()) else {
        return Err(fail(seq, format!("attempts {n}, want exactly 1")));
    };
    let provider = a.get("provider").and_then(Value::as_str).unwrap_or("<missing>");
    if provider != "mock" {
        return Err(fail(seq, format!("provider {provider}, want mock")));
    }
    let outcome = a.get("outcome").and_then(Value::as_str).unwrap_or("<missing>");
    if outcome != "ok" {
        return Err(fail(seq, format!("outcome {outcome}, want ok")));
    }
    let ms = a
        .get("ms")
        .and_then(Value::as_u64)
        .ok_or_else(|| fail(seq, format!("ms {:?} is not a non-negative integer", a.get("ms"))))?;
    let queue_ms = body.get("queue_ms").and_then(Value::as_u64).ok_or_else(|| {
        fail(
            seq,
            format!("queue_ms {:?} is not a non-negative integer", body.get("queue_ms")),
        )
    })?;
    if queue_ms > ms {
        return Err(fail(seq, format!("queue_ms {queue_ms} > ms {ms}")));
    }
    let provider_us = (ms - queue_ms) * 1_000;
    let overhead_us = round_trip_us.checked_sub(provider_us).ok_or_else(|| {
        fail(
            seq,
            format!("negative overhead: round trip {round_trip_us} us < provider {provider_us} us"),
        )
    })?;
    Ok(W2Sample {
        seq,
        round_trip_us,
        provider_us,
        overhead_us,
        queue_ms,
    })
}

/// W2 statistics over the complete samples; failures listed apart.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct W2Stats {
    pub n: u64,
    pub failures: Vec<Failure>,
    pub overhead_p50_us: u64,
    pub overhead_p99_us: u64,
    pub overhead_max_us: u64,
    pub provider_p50_ms: u64,
    pub provider_p99_ms: u64,
    pub round_trip_p50_us: u64,
    pub round_trip_p99_us: u64,
}

pub fn w2_stats(results: &[Result<W2Sample, Failure>]) -> W2Stats {
    let ok: Vec<&W2Sample> = results.iter().filter_map(|r| r.as_ref().ok()).collect();
    let failures: Vec<Failure> = results.iter().filter_map(|r| r.as_ref().err().cloned()).collect();
    let over: Vec<u64> = ok.iter().map(|s| s.overhead_us).collect();
    let prov: Vec<u64> = ok.iter().map(|s| s.provider_us / 1_000).collect();
    let rtt: Vec<u64> = ok.iter().map(|s| s.round_trip_us).collect();
    let p = |v: &[u64], pct| percentile(v, pct).unwrap_or(0);
    W2Stats {
        n: ok.len() as u64,
        failures,
        overhead_p50_us: p(&over, 50),
        overhead_p99_us: p(&over, 99),
        overhead_max_us: over.iter().copied().max().unwrap_or(0),
        provider_p50_ms: p(&prov, 50),
        provider_p99_ms: p(&prov, 99),
        round_trip_p50_us: p(&rtt, 50),
        round_trip_p99_us: p(&rtt, 99),
    }
}

/// W2 verdict (spec req 5); empty = pass.
pub fn w2_violations(s: &W2Stats) -> Vec<String> {
    let mut v = Vec::new();
    if s.n < MIN_N {
        v.push(format!("w2: n {} < {MIN_N}", s.n));
    }
    if !s.failures.is_empty() {
        v.push(format!("w2: {} failed samples", s.failures.len()));
    }
    if s.overhead_p50_us > OVERHEAD_P50_MAX_US {
        v.push(format!("w2: overhead p50 {} us > {OVERHEAD_P50_MAX_US}", s.overhead_p50_us));
    }
    if s.overhead_p99_us > OVERHEAD_P99_MAX_US {
        v.push(format!("w2: overhead p99 {} us > {OVERHEAD_P99_MAX_US}", s.overhead_p99_us));
    }
    if s.overhead_max_us > OVERHEAD_MAX_US {
        v.push(format!("w2: overhead max {} us > {OVERHEAD_MAX_US}", s.overhead_max_us));
    }
    v
}

// ---------- W3 ----------

/// One probe made while a slow call is in flight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeResult {
    /// The reply passed its check ([`adapter_probe_ok`] / [`core_probe_ok`]).
    pub ok: bool,
    /// Host wall time of the probe, ms (rounded up).
    pub wall_ms: u64,
    /// Host time the probe ended, µs on the run's `replay::timing::Stopwatch`.
    pub end_us: u64,
    pub detail: String,
}

/// One W3 call with its probes.
#[derive(Debug, Clone, PartialEq)]
pub struct W3Run {
    pub seq: u64,
    /// `None` when the request failed (client timeout, refused...).
    pub http_status: Option<u16>,
    pub body: Value,
    /// Host wall time t4 - t3, ms (rounded up).
    pub wall_ms: u64,
    /// t4, µs on the run's `replay::timing::Stopwatch`.
    pub end_us: u64,
    pub adapter_probe: Option<ProbeResult>,
    pub core_probe: Option<ProbeResult>,
    pub error: Option<String>,
}

/// Adapter probe passes on HTTP 200 with `status` `ok`.
pub fn adapter_probe_ok(http_status: u16, body: &Value) -> bool {
    http_status == 200 && body.get("status").and_then(Value::as_str) == Some("ok")
}

/// Core `/healthz` probe passes on HTTP 200.
pub fn core_probe_ok(http_status: u16) -> bool {
    http_status == 200
}

/// W3 run verdict (spec req 7); empty = pass.
pub fn w3_run_violations(r: &W3Run) -> Vec<String> {
    let mut v = Vec::new();
    let tag = format!("run {}", r.seq);
    match r.http_status {
        None => v.push(format!(
            "{tag}: no reply ({})",
            r.error.as_deref().unwrap_or("unknown error")
        )),
        Some(200) => {}
        Some(code) => v.push(format!("{tag}: http {code}")),
    }
    let status = r.body.get("status").and_then(Value::as_str).unwrap_or("<missing>");
    if status != "exhausted" {
        v.push(format!("{tag}: status {status}, want exhausted"));
    }
    match r.body.get("attempts").and_then(Value::as_array) {
        Some(a) if a.len() == 1 => {
            let provider = a[0].get("provider").and_then(Value::as_str).unwrap_or("<missing>");
            let outcome = a[0].get("outcome").and_then(Value::as_str).unwrap_or("<missing>");
            if provider != "mock" {
                v.push(format!("{tag}: provider {provider}, want mock"));
            }
            if outcome != "timeout" {
                v.push(format!("{tag}: outcome {outcome}, want timeout"));
            }
        }
        a => v.push(format!(
            "{tag}: attempts {}, want exactly 1",
            a.map_or(0, Vec::len)
        )),
    }
    if r.wall_ms < W3_WALL_MIN_MS {
        v.push(format!("{tag}: wall {} ms < {W3_WALL_MIN_MS} (deadline not waited on)", r.wall_ms));
    }
    if r.wall_ms > W3_WALL_MAX_MS {
        v.push(format!("{tag}: wall {} ms > {W3_WALL_MAX_MS}", r.wall_ms));
    }
    for (name, probe, max) in [
        ("adapter probe", &r.adapter_probe, PROBE_ADAPTER_MAX_MS),
        ("core probe", &r.core_probe, PROBE_CORE_MAX_MS),
    ] {
        match probe {
            None => v.push(format!("{tag}: {name} not made")),
            Some(p) => {
                if !p.ok {
                    v.push(format!("{tag}: {name} failed ({})", p.detail));
                }
                if p.wall_ms > max {
                    v.push(format!("{tag}: {name} {} ms > {max}", p.wall_ms));
                }
                if p.end_us >= r.end_us {
                    v.push(format!("{tag}: {name} ended at/after the slow call"));
                }
            }
        }
    }
    v
}

// ---------- leak check ----------

/// One reading of the W3 container.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProcReading {
    pub rss_kib: u64,
    pub threads: u64,
    pub processes: u64,
}

/// `(VmRSS KiB, Threads)` from `/proc/<pid>/status`; a missing or bad field
/// is an error.
pub fn parse_proc_status(text: &str) -> Result<(u64, u64), String> {
    let field = |name: &str| -> Result<u64, String> {
        let line = text
            .lines()
            .find_map(|l| l.strip_prefix(name).and_then(|r| r.strip_prefix(':')))
            .ok_or_else(|| format!("{name} missing in /proc status"))?;
        let mut parts = line.split_whitespace();
        let value = parts
            .next()
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or_else(|| format!("{name} value {line:?} is not an integer"))?;
        match (name, parts.next()) {
            ("VmRSS", Some("kB")) | ("Threads", None) => Ok(value),
            _ => Err(format!("{name} line {line:?} has an unexpected unit")),
        }
    };
    Ok((field("VmRSS")?, field("Threads")?))
}

/// Process lines of `docker top <name>` (the header line not counted).
pub fn count_top_processes(text: &str) -> Result<u64, String> {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let header = lines.next().ok_or("docker top printed nothing")?;
    let cols: Vec<&str> = header.split_whitespace().collect();
    if !cols.contains(&"PID") || !cols.contains(&"CMD") {
        return Err(format!("docker top header {header:?} has no PID/CMD columns"));
    }
    let n = lines.count() as u64;
    if n == 0 {
        return Err("docker top lists no process".into());
    }
    Ok(n)
}

/// Leak verdict (spec req 8); empty = pass.
pub fn leak_violations(base: &ProcReading, after: &ProcReading) -> Vec<String> {
    let mut v = Vec::new();
    if after.processes != base.processes {
        v.push(format!("leak: processes {} -> {}", base.processes, after.processes));
    }
    if after.threads > base.threads + LEAK_THREADS_TOL {
        v.push(format!(
            "leak: threads {} -> {} (> +{LEAK_THREADS_TOL})",
            base.threads, after.threads
        ));
    }
    if after.rss_kib > base.rss_kib + LEAK_RSS_TOL_KIB {
        v.push(format!(
            "leak: VmRSS {} -> {} KiB (> +{LEAK_RSS_TOL_KIB})",
            base.rss_kib, after.rss_kib
        ));
    }
    v
}

/// Times after the last W3 run at which the process count is read:
/// [`LEAK_SETTLE`], then every [`LEAK_READING_EVERY`], up to and including
/// [`LEAK_SETTLE`] + [`LEAK_STABLE_WINDOW`] (15, 20, ..., 75 s: 13 offsets).
pub fn leak_reading_offsets() -> Vec<Duration> {
    let end = LEAK_SETTLE + LEAK_STABLE_WINDOW;
    let mut out = Vec::new();
    let mut t = LEAK_SETTLE;
    while t <= end {
        out.push(t);
        t += LEAK_READING_EVERY;
    }
    out
}

/// Settle-stable process rule (CR-190 spec req 4). The combined verdict,
/// this plus [`leak_violations`] with `after.processes` = the last reading,
/// passes only when there are at least [`LEAK_STABLE_READINGS`] readings and
/// the last [`LEAK_STABLE_READINGS`] all equal `base`. Returns exactly one
/// violation when there are fewer readings than that, or when the last
/// reading equals `base` but the trailing readings are not all equal to it;
/// otherwise nothing (a last reading other than `base` is already reported
/// by [`leak_violations`] as `leak: processes B -> N`).
pub fn settle_process_violations(base: u64, readings: &[u64]) -> Vec<String> {
    let list = readings.iter().map(u64::to_string).collect::<Vec<_>>().join(", ");
    if readings.len() < LEAK_STABLE_READINGS {
        return vec![format!(
            "leak: processes baseline {base}: {} readings [{list}], want at least {LEAK_STABLE_READINGS}",
            readings.len()
        )];
    }
    if readings.last() != Some(&base) {
        return Vec::new();
    }
    let tail = &readings[readings.len() - LEAK_STABLE_READINGS..];
    if tail.iter().all(|&n| n == base) {
        Vec::new()
    } else {
        vec![format!(
            "leak: processes baseline {base}: last {LEAK_STABLE_READINGS} readings not all equal to it, readings [{list}]"
        )]
    }
}

/// Permit check: exactly two concurrent `mock:ok` replies, each HTTP 200,
/// `status` `ok`, `queue_ms` 0, no `busy` attempt. Empty = pass.
pub fn permit_violations(replies: &[(u16, Value)]) -> Vec<String> {
    let mut v = Vec::new();
    if replies.len() != 2 {
        v.push(format!("permit: {} replies, want 2", replies.len()));
    }
    for (i, (code, body)) in replies.iter().enumerate() {
        if *code != 200 {
            v.push(format!("permit {i}: http {code}"));
        }
        let status = body.get("status").and_then(Value::as_str).unwrap_or("<missing>");
        if status != "ok" {
            v.push(format!("permit {i}: status {status}"));
        }
        match body.get("queue_ms").and_then(Value::as_u64) {
            Some(0) => {}
            q => v.push(format!("permit {i}: queue_ms {q:?}, want 0")),
        }
        let busy = body
            .get("attempts")
            .and_then(Value::as_array)
            .is_some_and(|a| a.iter().any(|x| x.get("outcome").and_then(Value::as_str) == Some("busy")));
        if busy {
            v.push(format!("permit {i}: busy attempt"));
        }
    }
    v
}

// ---------- summary ----------

/// One W3 case after its 200 runs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct W3Case {
    pub runs: u64,
    pub wall_max_ms: u64,
    pub probe_adapter_max_ms: u64,
    pub probe_core_max_ms: u64,
    pub base: ProcReading,
    pub after: ProcReading,
    /// Run, probe and permit violations.
    pub violations: Vec<String>,
}

impl W3Case {
    /// Every violation of the case, the leak check and run count included.
    pub fn all_violations(&self, name: &str) -> Vec<String> {
        let mut v: Vec<String> = self.violations.iter().map(|s| format!("{name}: {s}")).collect();
        if self.runs != W3_RUNS {
            v.push(format!("{name}: {} runs, want {W3_RUNS}", self.runs));
        }
        v.extend(leak_violations(&self.base, &self.after).into_iter().map(|s| format!("{name}: {s}")));
        v
    }
}

/// Everything `w2w3-summary.json` is rendered from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    pub w2: W2Stats,
    pub delay: W3Case,
    pub hang: W3Case,
    /// Wall time of the whole live run, ms.
    pub wall_ms: u64,
}

fn delta(a: u64, b: u64) -> i64 {
    i64::try_from(b).unwrap_or(i64::MAX) - i64::try_from(a).unwrap_or(i64::MAX)
}

fn is_lower_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl Summary {
    pub fn violations(&self) -> Vec<String> {
        let mut v = w2_violations(&self.w2);
        v.extend(self.delay.all_violations("w3 delay"));
        v.extend(self.hang.all_violations("w3 hang"));
        if self.wall_ms > WALL_CAP_MS {
            v.push(format!("wall {} ms > {WALL_CAP_MS}", self.wall_ms));
        }
        v
    }

    pub fn pass(&self) -> bool {
        self.violations().is_empty()
    }

    /// `numbers{}` in [`W2W3_NUMBER_KEYS`] order. Leak deltas are the worse
    /// (larger) of the two cases and may be negative.
    pub fn numbers(&self) -> Vec<(&'static str, i64)> {
        let i = |x: u64| i64::try_from(x).unwrap_or(i64::MAX);
        let (d, h) = (&self.delay, &self.hang);
        let values = [
            i(self.w2.n),
            i(self.w2.failures.len() as u64),
            i(self.w2.overhead_p50_us),
            i(self.w2.overhead_p99_us),
            i(self.w2.overhead_max_us),
            i(self.w2.provider_p50_ms),
            i(self.w2.provider_p99_ms),
            i(d.runs),
            i(d.wall_max_ms),
            i(h.runs),
            i(h.wall_max_ms),
            i(d.probe_adapter_max_ms.max(h.probe_adapter_max_ms)),
            i(d.probe_core_max_ms.max(h.probe_core_max_ms)),
            delta(d.base.threads, d.after.threads).max(delta(h.base.threads, h.after.threads)),
            delta(d.base.processes, d.after.processes).max(delta(h.base.processes, h.after.processes)),
            delta(d.base.rss_kib, d.after.rss_kib).max(delta(h.base.rss_kib, h.after.rss_kib)),
            i(self.wall_ms),
            i(self.violations().len() as u64),
        ];
        W2W3_NUMBER_KEYS.into_iter().zip(values).collect()
    }

    /// `w2w3-summary.json` text in the 03-w3 §1.3 top-level shape. Refuses a
    /// commit that is not 40 lowercase hex, no digests, or a digest that is
    /// not `sha256:` + 64 lowercase hex.
    pub fn render(&self, commit: &str, image_digests: &[String]) -> Result<String, SummaryError> {
        if !is_lower_hex(commit, 40) {
            return Err(SummaryError::BadCommit);
        }
        if image_digests.is_empty() {
            return Err(SummaryError::NoDigests);
        }
        for d in image_digests {
            if !d.strip_prefix("sha256:").is_some_and(|h| is_lower_hex(h, 64)) {
                return Err(SummaryError::BadDigest(d.clone()));
            }
        }
        let numbers: serde_json::Map<String, Value> =
            self.numbers().into_iter().map(|(k, v)| (k.to_string(), v.into())).collect();
        let doc = json!({
            "unit": UNIT,
            "commit": commit,
            "image_digests": image_digests,
            "pass": self.pass(),
            "numbers": numbers,
        });
        Ok(format!("{doc:#}\n"))
    }
}

/// Digests from `CR174_IMAGE_DIGESTS`: space, comma or newline separated.
pub fn parse_digests(text: &str) -> Vec<String> {
    text.split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod live;

#[cfg(test)]
#[path = "w2w3_tests.rs"]
mod tests;
