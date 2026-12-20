//! CR-174 no-stack self-tests (red first). No socket, no process, no
//! container: every input is built here. The 200-sample W2 set has known
//! nearest-rank figures, worked out next to each assert.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]

use super::*;
use serde_json::json;
use std::path::PathBuf;

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

fn digest(c: char) -> String {
    format!("sha256:{}", c.to_string().repeat(64))
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn ai_dir() -> PathBuf {
    repo_root().join("tests").join("e2e").join("latency").join("ai")
}

/// A good W2 reply: one `mock` attempt `ok`, step `ms`, `queue_ms`.
fn ok_reply(ms: u64, queue_ms: u64) -> serde_json::Value {
    json!({
        "status": "ok",
        "provider": "mock",
        "model": "mock",
        "latency_ms": ms,
        "queue_ms": queue_ms,
        "attempts": [{"provider": "mock", "outcome": "ok", "ms": ms}],
        "json": {"kind": "booking"}
    })
}

/// A good W3 reply: chain exhausted after one `mock` timeout.
fn exhausted_reply() -> serde_json::Value {
    json!({
        "status": "exhausted",
        "attempts": [{"provider": "mock", "outcome": "timeout", "ms": 5450}]
    })
}

fn sample(seq: u64, rtt_us: u64, ms: u64, queue_ms: u64) -> Result<W2Sample, Failure> {
    w2_sample(seq, 1_000_000, 1_000_000 + rtt_us, 200, &ok_reply(ms, queue_ms))
}

/// 200 complete samples, provider 800 ms each, overhead of sample i
/// (1-based) = i * 10 us. Nearest rank: p50 = rank 100 -> 1000 us,
/// p99 = rank 198 -> 1980 us, max = 2000 us.
fn known_set() -> Vec<Result<W2Sample, Failure>> {
    (1..=200u64)
        .map(|i| sample(i, 800_000 + i * 10, 800, 0))
        .collect()
}

/// A W2 stats value with every figure inside the M29 row.
fn good_w2() -> W2Stats {
    w2_stats(&known_set())
}

fn probe(ok: bool, wall_ms: u64, end_us: u64) -> ProbeResult {
    ProbeResult {
        ok,
        wall_ms,
        end_us,
        detail: String::new(),
    }
}

/// A W3 run that passes: 5450 ms, both probes fast and done at ~1 s.
fn good_run() -> W3Run {
    W3Run {
        seq: 1,
        http_status: Some(200),
        body: exhausted_reply(),
        wall_ms: 5_450,
        end_us: 10_000_000,
        adapter_probe: Some(probe(true, 3, 5_600_000)),
        core_probe: Some(probe(true, 20, 5_700_000)),
        error: None,
    }
}

fn reading(rss_kib: u64, threads: u64, processes: u64) -> ProcReading {
    ProcReading {
        rss_kib,
        threads,
        processes,
    }
}

fn good_case() -> W3Case {
    W3Case {
        runs: W3_RUNS,
        wall_max_ms: 5_460,
        probe_adapter_max_ms: 4,
        probe_core_max_ms: 30,
        base: reading(20_000, 10, 1),
        after: reading(20_500, 11, 1),
        violations: Vec::new(),
    }
}

fn good_summary() -> Summary {
    Summary {
        w2: good_w2(),
        delay: good_case(),
        hang: good_case(),
        wall_ms: 2_400_000,
    }
}

fn parse(text: &str) -> serde_json::Value {
    serde_json::from_str(text).unwrap()
}

// ---------- budgets (cited constants) ----------

#[test]
fn w2w3_budget_constants_are_the_cited_rows() {
    // 04-lld/01-budgets-edge.md row M29 own overhead 2 / 10 / 50 ms.
    assert_eq!(OVERHEAD_P50_MAX_US, 2_000);
    assert_eq!(OVERHEAD_P99_MAX_US, 10_000);
    assert_eq!(OVERHEAD_MAX_US, 50_000);
    // Request window and the W3 band 5450 .. 5450 + 50.
    assert_eq!(CLOUD_WINDOW_MS, 5450);
    assert_eq!(W3_WALL_MIN_MS, 5450);
    assert_eq!(W3_WALL_MAX_MS, 5500);
    // Probes: M29 max, U2.09 max (02-w2-wiring).
    assert_eq!(PROBE_ADAPTER_MAX_MS, 50);
    assert_eq!(PROBE_CORE_MAX_MS, 2500);
    // Leak tolerance fixed before the run.
    assert_eq!(LEAK_RSS_TOL_KIB, 16_384);
    assert_eq!(LEAK_THREADS_TOL, 2);
    assert_eq!(LEAK_SETTLE, std::time::Duration::from_secs(15));
    // Counts and the run cap (03-w3 §5 U3.02b, 1 h).
    assert_eq!(W2_CALLS, 200);
    assert_eq!(W3_RUNS, 200);
    assert_eq!(WALL_CAP_MS, 3_600_000);
    assert_eq!(W3_CLIENT_TIMEOUT, std::time::Duration::from_secs(40));
}

#[test]
fn w2w3_request_body_shape() {
    let body = extract_body(&json!({"text": "x"}), "mock", "cr174-w2-7");
    assert_eq!(body["job"], "wa_intent");
    assert_eq!(body["prompt_ver"], "p1");
    assert_eq!(body["schema_ver"], "v1");
    assert_eq!(body["input"], json!({"text": "x"}));
    assert_eq!(body["ctx"], json!({}));
    assert_eq!(body["chain"], json!([{"provider": "mock", "cap_ms": null}]));
    assert_eq!(body["claim_key"], "cr174-w2-7");
    assert_eq!(body["attempt_id"], 1);
    assert_eq!(body["cloud_window_ms"], 5450);
    assert_eq!(body["local_deadline_ms"], 12000);
    let probe = extract_body(&json!({"text": "y"}), "mock:ok", "p-1");
    assert_eq!(probe["chain"], json!([{"provider": "mock:ok", "cap_ms": null}]));
}

// ---------- W2 overhead computation ----------

#[test]
fn w2_overhead_subtracts_provider_time() {
    // rtt 801 234 us, provider 800 ms -> overhead 1 234 us.
    let s = sample(1, 801_234, 800, 0).unwrap();
    assert_eq!(s.round_trip_us, 801_234);
    assert_eq!(s.provider_us, 800_000);
    assert_eq!(s.overhead_us, 1_234);
}

#[test]
fn w2_overhead_keeps_queue_time() {
    // ms 803 includes a 3 ms permit wait: provider = 800 ms, the 3 ms of
    // queue stay in our overhead: 804 500 - 800 000 = 4 500 us.
    let s = sample(2, 804_500, 803, 3).unwrap();
    assert_eq!(s.provider_us, 800_000);
    assert_eq!(s.overhead_us, 4_500);
    assert_eq!(s.queue_ms, 3);
}

#[test]
fn w2_invalid_samples_are_failures_with_reasons() {
    let t3 = 1_000_000;
    let t4 = 1_801_000;
    let mut cases: Vec<(&str, u16, serde_json::Value)> = Vec::new();
    cases.push(("http", 500, ok_reply(800, 0)));
    let mut v = ok_reply(800, 0);
    v["status"] = json!("exhausted");
    cases.push(("status", 200, v));
    let mut v = ok_reply(800, 0);
    v["attempts"] = json!([]);
    cases.push(("attempts", 200, v));
    let mut v = ok_reply(800, 0);
    v["attempts"] = json!([
        {"provider": "mock", "outcome": "busy", "ms": 0},
        {"provider": "mock", "outcome": "ok", "ms": 800}
    ]);
    cases.push(("attempts", 200, v));
    let mut v = ok_reply(800, 0);
    v["attempts"][0]["provider"] = json!("mock:ok");
    cases.push(("provider", 200, v));
    let mut v = ok_reply(800, 0);
    v["attempts"][0]["outcome"] = json!("timeout");
    cases.push(("outcome", 200, v));
    let mut v = ok_reply(800, 0);
    v["attempts"][0]["ms"] = json!(800.5);
    cases.push(("ms", 200, v));
    let mut v = ok_reply(800, 0);
    v["attempts"][0]["ms"] = json!("800");
    cases.push(("ms", 200, v));
    let mut v = ok_reply(800, 0);
    v.as_object_mut().unwrap().remove("queue_ms");
    cases.push(("queue_ms", 200, v));
    let mut v = ok_reply(800, 0);
    v["queue_ms"] = json!(-1);
    cases.push(("queue_ms", 200, v));
    cases.push(("queue_ms", 200, ok_reply(800, 801)));
    // rtt 799 ms < provider 800 ms: negative overhead.
    cases.push(("negative", 200, ok_reply(800, 0)));

    let n_cases = cases.len();
    let mut results = Vec::new();
    for (i, (want, code, body)) in cases.into_iter().enumerate() {
        let seq = 100 + i as u64;
        let end = if want == "negative" { t3 + 799_000 } else { t4 };
        let r = w2_sample(seq, t3, end, code, &body);
        let f = r.expect_err(&format!("case {want} must fail"));
        assert_eq!(f.seq, seq);
        assert!(
            f.reason.contains(want),
            "case {want}: reason {:?} must name it",
            f.reason
        );
        results.push(Err(f));
    }
    // Mixed with 3 good samples: n counts only complete samples.
    results.push(sample(1, 801_000, 800, 0));
    results.push(sample(2, 802_000, 800, 0));
    results.push(sample(3, 803_000, 800, 0));
    let stats = w2_stats(&results);
    assert_eq!(stats.n, 3);
    assert_eq!(stats.failures.len(), n_cases);
    assert_eq!(stats.overhead_max_us, 3_000, "failures stay out of the stats");
    assert!(!w2_violations(&stats).is_empty());
}

#[test]
fn w2_t4_before_t3_is_a_failure() {
    let r = w2_sample(9, 2_000_000, 1_000_000, 200, &ok_reply(800, 0));
    assert!(r.is_err());
}

#[test]
fn w2_known_200_set_percentiles() {
    let s = w2_stats(&known_set());
    assert_eq!(s.n, 200);
    assert!(s.failures.is_empty());
    assert_eq!(s.overhead_p50_us, 1_000);
    assert_eq!(s.overhead_p99_us, 1_980);
    assert_eq!(s.overhead_max_us, 2_000);
    assert_eq!(s.provider_p50_ms, 800);
    assert_eq!(s.provider_p99_ms, 800);
    assert_eq!(s.round_trip_p50_us, 801_000);
    assert_eq!(s.round_trip_p99_us, 801_980);
    assert!(w2_violations(&s).is_empty());
}

#[test]
fn w2_provider_percentiles_exclude_queue() {
    // Provider ms rise 1..=200 (queue 1 ms each, ms = p + 1): p50 = 100,
    // p99 = 198.
    let set: Vec<_> = (1..=200u64)
        .map(|p| sample(p, p * 1_000 + 1_500, p + 1, 1))
        .collect();
    let s = w2_stats(&set);
    assert_eq!(s.n, 200);
    assert_eq!(s.provider_p50_ms, 100);
    assert_eq!(s.provider_p99_ms, 198);
    // Overhead = 1 500 us for all (the queue 1 ms is inside it).
    assert_eq!(s.overhead_p50_us, 1_500);
    assert_eq!(s.overhead_max_us, 1_500);
}

/// Stats with one figure moved; the others well inside the row.
fn stats_with(n: u64, p50: u64, p99: u64, max: u64) -> W2Stats {
    let mut s = good_w2();
    s.n = n;
    s.overhead_p50_us = p50;
    s.overhead_p99_us = p99;
    s.overhead_max_us = max;
    s
}

#[test]
fn w2_verdict_n_boundary() {
    assert!(!w2_violations(&stats_with(199, 1_000, 2_000, 3_000)).is_empty());
    assert!(w2_violations(&stats_with(200, 1_000, 2_000, 3_000)).is_empty());
    // Any failure fails, even with n >= 200.
    let mut s = stats_with(200, 1_000, 2_000, 3_000);
    s.failures.push(Failure {
        seq: 201,
        reason: "http 500".into(),
    });
    assert!(!w2_violations(&s).is_empty());
}

#[test]
fn w2_verdict_p50_boundary() {
    assert!(w2_violations(&stats_with(200, 2_000, 2_000, 3_000)).is_empty());
    assert!(!w2_violations(&stats_with(200, 2_001, 2_001, 3_000)).is_empty());
}

#[test]
fn w2_verdict_p99_boundary() {
    assert!(w2_violations(&stats_with(200, 1_000, 10_000, 10_000)).is_empty());
    assert!(!w2_violations(&stats_with(200, 1_000, 10_001, 10_001)).is_empty());
}

#[test]
fn w2_verdict_max_boundary() {
    assert!(w2_violations(&stats_with(200, 1_000, 2_000, 50_000)).is_empty());
    assert!(!w2_violations(&stats_with(200, 1_000, 2_000, 50_001)).is_empty());
}

#[test]
fn w2_empty_set_fails() {
    let s = w2_stats(&[]);
    assert_eq!(s.n, 0);
    assert!(!w2_violations(&s).is_empty());
}

// ---------- W3 run verdict ----------

#[test]
fn w3_good_run_passes() {
    assert_eq!(w3_run_violations(&good_run()), Vec::<String>::new());
}

#[test]
fn w3_outcome_and_status_checks() {
    let mut bad = Vec::new();
    let mut r = good_run();
    r.http_status = Some(500);
    bad.push(r);
    let mut r = good_run();
    r.http_status = None;
    r.error = Some("timed out".into());
    bad.push(r);
    let mut r = good_run();
    r.body["status"] = json!("ok");
    bad.push(r);
    let mut r = good_run();
    r.body["attempts"][0]["outcome"] = json!("ok");
    bad.push(r);
    let mut r = good_run();
    r.body["attempts"][0]["outcome"] = json!("error");
    bad.push(r);
    let mut r = good_run();
    r.body["attempts"][0]["provider"] = json!("mock:timeout");
    bad.push(r);
    let mut r = good_run();
    r.body["attempts"] = json!([]);
    bad.push(r);
    let mut r = good_run();
    r.body["attempts"] = json!([
        {"provider": "mock", "outcome": "timeout", "ms": 5450},
        {"provider": "mock", "outcome": "timeout", "ms": 0}
    ]);
    bad.push(r);
    let mut r = good_run();
    r.body["attempts"] = json!([{"provider": "mock", "outcome": "busy", "ms": 0}]);
    bad.push(r);
    for (i, r) in bad.iter().enumerate() {
        assert!(!w3_run_violations(r).is_empty(), "bad run {i} must fail");
    }
}

#[test]
fn w3_wall_time_band() {
    let at = |ms: u64| {
        let mut r = good_run();
        r.wall_ms = ms;
        w3_run_violations(&r).is_empty()
    };
    assert!(!at(5449), "5449 ms is an instant fail, not a waited deadline");
    assert!(at(5450));
    assert!(at(5500));
    assert!(!at(5501), "5501 ms is over 5450 + the M29 50 ms max");
    assert!(!at(30_000), "a 30 s answer means the deadline was not enforced");
    assert!(!at(0));
}

#[test]
fn w3_probe_must_be_fast() {
    let mut r = good_run();
    r.adapter_probe = Some(probe(true, 50, 5_600_000));
    r.core_probe = Some(probe(true, 2_500, 5_700_000));
    assert!(w3_run_violations(&r).is_empty(), "limits are inclusive");

    let mut r = good_run();
    r.adapter_probe = Some(probe(true, 51, 5_600_000));
    assert!(!w3_run_violations(&r).is_empty(), "adapter probe 51 ms");

    let mut r = good_run();
    r.core_probe = Some(probe(true, 2_501, 5_700_000));
    assert!(!w3_run_violations(&r).is_empty(), "core probe 2501 ms");
}

#[test]
fn w3_probe_must_succeed_and_exist() {
    let mut r = good_run();
    r.adapter_probe = Some(probe(false, 3, 5_600_000));
    assert!(!w3_run_violations(&r).is_empty());
    let mut r = good_run();
    r.core_probe = Some(probe(false, 20, 5_700_000));
    assert!(!w3_run_violations(&r).is_empty());
    let mut r = good_run();
    r.adapter_probe = None;
    assert!(!w3_run_violations(&r).is_empty());
    let mut r = good_run();
    r.core_probe = None;
    assert!(!w3_run_violations(&r).is_empty());
}

#[test]
fn w3_probe_ending_after_the_slow_call_fails() {
    let mut r = good_run();
    r.adapter_probe = Some(probe(true, 3, r.end_us + 1));
    assert!(!w3_run_violations(&r).is_empty());
    let mut r = good_run();
    r.core_probe = Some(probe(true, 20, r.end_us + 1));
    assert!(!w3_run_violations(&r).is_empty());
    let mut r = good_run();
    r.core_probe = Some(probe(true, 20, r.end_us));
    assert!(
        !w3_run_violations(&r).is_empty(),
        "a probe must end before the slow call, not with it"
    );
}

#[test]
fn w3_probe_reply_checks() {
    // Adapter probe: 200 with status ok; core probe: 200.
    assert!(adapter_probe_ok(200, &ok_reply(0, 0)));
    assert!(!adapter_probe_ok(200, &exhausted_reply()));
    assert!(!adapter_probe_ok(503, &ok_reply(0, 0)));
    assert!(core_probe_ok(200));
    assert!(!core_probe_ok(503));
    assert!(!core_probe_ok(404));
}

#[test]
fn w3_wall_ms_rounds_up() {
    // 5 500 001 us is over 5500 ms; truncating would hide it.
    assert_eq!(ceil_ms(5_500_001), 5_501);
    assert_eq!(ceil_ms(5_500_000), 5_500);
    assert_eq!(ceil_ms(0), 0);
}

// ---------- leak check ----------

#[test]
fn leak_equal_to_baseline_passes() {
    let b = reading(40_000, 12, 1);
    assert!(leak_violations(&b, &b).is_empty());
    // Shrinking is not a leak.
    assert!(leak_violations(&b, &reading(30_000, 10, 1)).is_empty());
}

#[test]
fn leak_process_plus_one_fails() {
    let b = reading(40_000, 12, 1);
    assert!(!leak_violations(&b, &reading(40_000, 12, 2)).is_empty());
}

#[test]
fn leak_process_count_must_equal_baseline() {
    // Fewer processes after the run is not "equal to baseline" either.
    let b = reading(40_000, 12, 2);
    assert!(!leak_violations(&b, &reading(40_000, 12, 1)).is_empty());
}

#[test]
fn leak_threads_tolerance() {
    let b = reading(40_000, 12, 1);
    assert!(leak_violations(&b, &reading(40_000, 14, 1)).is_empty());
    assert!(!leak_violations(&b, &reading(40_000, 15, 1)).is_empty());
}

#[test]
fn leak_rss_tolerance() {
    let b = reading(40_000, 12, 1);
    assert!(leak_violations(&b, &reading(40_000 + 16_384, 12, 1)).is_empty());
    assert!(!leak_violations(&b, &reading(40_000 + 16_385, 12, 1)).is_empty());
}

#[test]
fn leak_permit_check() {
    let ok = (200u16, ok_reply(0, 0));
    assert!(permit_violations(&[ok.clone(), ok.clone()]).is_empty());

    let mut busy = ok_reply(0, 0);
    busy["attempts"] = json!([
        {"provider": "mock:ok", "outcome": "busy", "ms": 0},
        {"provider": "mock:ok", "outcome": "ok", "ms": 0}
    ]);
    assert!(!permit_violations(&[ok.clone(), (200, busy)]).is_empty());

    let queued = ok_reply(1, 1);
    assert!(!permit_violations(&[ok.clone(), (200, queued)]).is_empty());

    let mut exhausted = exhausted_reply();
    exhausted["attempts"] = json!([{"provider": "mock:ok", "outcome": "busy", "ms": 0}]);
    exhausted["queue_ms"] = json!(0);
    assert!(!permit_violations(&[ok.clone(), (200, exhausted)]).is_empty());

    assert!(!permit_violations(&[ok.clone(), (503, ok_reply(0, 0))]).is_empty());
    let mut no_queue = ok_reply(0, 0);
    no_queue.as_object_mut().unwrap().remove("queue_ms");
    assert!(!permit_violations(&[ok.clone(), (200, no_queue)]).is_empty());
    // Exactly two calls.
    assert!(!permit_violations(std::slice::from_ref(&ok)).is_empty());
    assert!(!permit_violations(&[]).is_empty());
}

// ---------- parsers ----------

const PROC_STATUS: &str = "Name:\ttoolaah-ai-adap\n\
Umask:\t0022\n\
State:\tS (sleeping)\n\
Pid:\t1\n\
VmPeak:\t  123456 kB\n\
VmHWM:\t   45678 kB\n\
VmRSS:\t   41234 kB\n\
RssAnon:\t   30000 kB\n\
Threads:\t13\n\
SigQ:\t0/127574\n";

#[test]
fn parse_proc_status_reads_rss_and_threads() {
    assert_eq!(parse_proc_status(PROC_STATUS), Ok((41_234, 13)));
}

#[test]
fn parse_proc_status_missing_field_is_an_error() {
    let no_rss: String = PROC_STATUS
        .lines()
        .filter(|l| !l.starts_with("VmRSS"))
        .map(|l| format!("{l}\n"))
        .collect();
    assert!(parse_proc_status(&no_rss).is_err());
    let no_threads: String = PROC_STATUS
        .lines()
        .filter(|l| !l.starts_with("Threads"))
        .map(|l| format!("{l}\n"))
        .collect();
    assert!(parse_proc_status(&no_threads).is_err());
    assert!(parse_proc_status("").is_err());
    assert!(parse_proc_status("VmRSS:\tlots kB\nThreads:\t3\n").is_err());
    // VmHWM / RssAnon must not be read as VmRSS.
    assert!(parse_proc_status("VmHWM:\t5 kB\nRssAnon:\t5 kB\nThreads:\t3\n").is_err());
    // Field names match whole, at the start of the line.
    assert!(parse_proc_status("XVmRSS:\t5 kB\nThreads:\t3\n").is_err());
    assert!(parse_proc_status("VmRSS:\t5 kB\nNoThreads:\t3\n").is_err());
    assert!(parse_proc_status("VmRSS:\t5 MB\nThreads:\t3\n").is_err());
}

#[test]
fn count_top_processes_counts_lines_after_the_header() {
    let top = "UID                 PID                 PPID                C                   STIME               TTY                 TIME                CMD\n\
root                12345               12320               0                   05:30               ?                   00:00:01            /usr/local/bin/toolaah-ai-adapter --config /etc/toolaah/site.toml\n";
    assert_eq!(count_top_processes(top), Ok(1));
    let two = format!("{top}root 12400 12345 0 05:31 ? 00:00:00 cat\n\n");
    assert_eq!(count_top_processes(&two), Ok(2));
    assert!(count_top_processes("").is_err());
    assert!(count_top_processes("\n\n").is_err());
    assert!(count_top_processes("Error: No such container: x\n").is_err());
}

// ---------- summary rendering ----------

#[test]
fn summary_top_level_shape() {
    let text = good_summary().render(COMMIT, &[digest('a'), digest('b')]).unwrap();
    let v = parse(&text);
    let keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(keys, ["commit", "image_digests", "numbers", "pass", "unit"]);
    assert_eq!(v["unit"], "U3.02b");
    assert_eq!(v["commit"], COMMIT);
    assert_eq!(v["image_digests"], json!([digest('a'), digest('b')]));
    assert_eq!(v["pass"], true);
}

#[test]
fn summary_numbers_are_the_w2w3_keys_and_integers() {
    let v = parse(&good_summary().render(COMMIT, &[digest('a')]).unwrap());
    let numbers = v["numbers"].as_object().unwrap();
    for k in [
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
    ] {
        assert!(numbers.contains_key(k), "numbers.{k} missing");
    }
    for (k, val) in numbers {
        assert!(val.is_i64() || val.is_u64(), "numbers.{k} = {val} is not an integer");
    }
    for k in super::super::NUMBER_KEYS {
        if k != "wall_ms" && k != "violations" {
            assert!(!numbers.contains_key(k), "real-clock key {k} must not be filled");
        }
    }
    assert_eq!(numbers["w2_n"], 200);
    assert_eq!(numbers["w2_failures"], 0);
    assert_eq!(numbers["w2_overhead_p50_us"], 1_000);
    assert_eq!(numbers["w2_overhead_p99_us"], 1_980);
    assert_eq!(numbers["w2_overhead_max_us"], 2_000);
    assert_eq!(numbers["w2_provider_p50_ms"], 800);
    assert_eq!(numbers["w3_delay_runs"], 200);
    assert_eq!(numbers["w3_hang_runs"], 200);
    assert_eq!(numbers["w3_delay_wall_max_ms"], 5_460);
    assert_eq!(numbers["w3_probe_adapter_max_ms"], 4);
    assert_eq!(numbers["w3_probe_core_max_ms"], 30);
    assert_eq!(numbers["leak_threads_delta"], 1);
    assert_eq!(numbers["leak_processes_delta"], 0);
    assert_eq!(numbers["leak_rss_delta_kib"], 500);
    assert_eq!(numbers["wall_ms"], 2_400_000);
    assert_eq!(numbers["violations"], 0);
}

#[test]
fn summary_leak_deltas_take_the_worse_case_and_may_be_negative() {
    let mut s = good_summary();
    s.delay.after = reading(19_000, 9, 1);
    s.hang.after = reading(19_500, 9, 1);
    let v = parse(&s.render(COMMIT, &[digest('a')]).unwrap());
    assert_eq!(v["numbers"]["leak_rss_delta_kib"], -500);
    assert_eq!(v["numbers"]["leak_threads_delta"], -1);
    let mut s = good_summary();
    s.hang.after = reading(21_000, 12, 1);
    let v = parse(&s.render(COMMIT, &[digest('a')]).unwrap());
    assert_eq!(v["numbers"]["leak_rss_delta_kib"], 1_000);
    assert_eq!(v["numbers"]["leak_threads_delta"], 2);
}

#[test]
fn summary_pass_needs_every_part() {
    let render = |s: &Summary| parse(&s.render(COMMIT, &[digest('a')]).unwrap());
    assert_eq!(render(&good_summary())["pass"], true);

    let mut s = good_summary();
    s.w2.overhead_p50_us = 2_001;
    let v = render(&s);
    assert_eq!(v["pass"], false, "W2 breach");
    assert!(v["numbers"]["violations"].as_u64().unwrap() >= 1);

    let mut s = good_summary();
    s.w2.n = 199;
    assert_eq!(render(&s)["pass"], false, "W2 n 199");

    let mut s = good_summary();
    s.delay.violations.push("run 7: wall 30001 ms".into());
    assert_eq!(render(&s)["pass"], false, "W3 delay case");

    let mut s = good_summary();
    s.hang.violations.push("run 9: outcome ok".into());
    assert_eq!(render(&s)["pass"], false, "W3 hang case");

    let mut s = good_summary();
    s.hang.runs = 199;
    assert_eq!(render(&s)["pass"], false, "W3 hang 199 runs");

    let mut s = good_summary();
    s.delay.after = reading(20_000 + 16_385, 10, 1);
    assert_eq!(render(&s)["pass"], false, "leak in the delay case");

    let mut s = good_summary();
    s.hang.after = reading(20_000, 10, 2);
    assert_eq!(render(&s)["pass"], false, "process leak in the hang case");

    let mut s = good_summary();
    s.wall_ms = 3_600_000;
    assert_eq!(render(&s)["pass"], true, "wall cap is inclusive");
    s.wall_ms = 3_600_001;
    assert_eq!(render(&s)["pass"], false, "wall over the 1 h cap");
}

#[test]
fn summary_refuses_bad_commit_and_digests() {
    let s = good_summary();
    assert_eq!(s.render("abc", &[digest('a')]), Err(SummaryError::BadCommit));
    assert_eq!(
        s.render(&COMMIT.to_uppercase(), &[digest('a')]),
        Err(SummaryError::BadCommit)
    );
    assert_eq!(s.render(COMMIT, &[]), Err(SummaryError::NoDigests));
    let bad = "sha256:XYZ".to_string();
    assert_eq!(s.render(COMMIT, std::slice::from_ref(&bad)), Err(SummaryError::BadDigest(bad)));
    let short = format!("sha256:{}", "a".repeat(63));
    assert!(s.render(COMMIT, &[short]).is_err());
    let no_prefix = "a".repeat(64);
    assert!(s.render(COMMIT, &[no_prefix]).is_err());
}

#[test]
fn summary_file_is_not_the_real_clock_summary() {
    assert_eq!(SUMMARY_FILE, "w2w3-summary.json");
    assert_ne!(SUMMARY_FILE, "summary.json");
}

#[test]
fn image_digest_list_parses_from_env_text() {
    let a = digest('a');
    let b = digest('b');
    assert_eq!(parse_digests(&format!("{a} {b}\n")), vec![a.clone(), b.clone()]);
    assert_eq!(parse_digests(&format!("{a},{b}")), vec![a, b]);
    assert!(parse_digests("  ").is_empty());
}

// ---------- fixtures and registration ----------

#[test]
fn w3_fixtures_have_the_spec_delays() {
    let dir = ai_dir().join("fixtures").join("wa_intent");
    let gc04a: serde_json::Value = serde_json::from_slice(
        &std::fs::read(
            repo_root()
                .join("tests")
                .join("ai-fixtures")
                .join("wa_intent")
                .join("94dde480a27bf26f839337c4f072569fb588c3040c7601a18360fbe57d606077.json"),
        )
        .unwrap(),
    )
    .unwrap();
    for (key, delay) in [(DELAY_KEY, 30_000u64), (HANG_KEY, 4_294_967_295u64)] {
        let v: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join(format!("{key}.json"))).unwrap()).unwrap();
        assert_eq!(v["outcome"], "ok", "{key}");
        assert_eq!(v["delay_ms"].as_u64(), Some(delay), "{key}");
        assert_eq!(v["json"], gc04a["json"], "{key}: json copied from GC-04a");
    }
    assert_eq!(DELAY_INPUT, json!({"text": "CR-174 W3 delay 30s"}).to_string());
    assert_eq!(HANG_INPUT, json!({"text": "CR-174 W3 hang"}).to_string());
    let readme = std::fs::read_to_string(ai_dir().join("fixtures").join("README.md")).unwrap();
    for needle in [DELAY_KEY, HANG_KEY, DELAY_INPUT, HANG_INPUT, "sha256sum"] {
        assert!(readme.contains(needle), "fixtures/README.md must list {needle}");
    }
}

#[test]
fn w2w3_is_registered_and_live_tests_are_ignored() {
    let mod_rs = std::fs::read_to_string(ai_dir().join("mod.rs")).unwrap();
    assert!(mod_rs.contains("#[cfg(test)]\nmod w2w3;"));
    assert!(mod_rs.contains("G7"));
    let src = std::fs::read_to_string(ai_dir().join("w2w3.rs")).unwrap();
    assert!(src.contains("#[cfg(test)]\nmod live;"));
    let live = std::fs::read_to_string(ai_dir().join("w2w3").join("live.rs")).unwrap();
    let ignore = "#[ignore = \"needs a running compose.test.yml stack with the scratch W3 adapter; see latency/ai/w2w3.rs\"]";
    for name in [
        "fn w2w3_live_1_w2_overhead",
        "fn w2w3_live_2_w3_delay_30s",
        "fn w2w3_live_3_w3_hang",
    ] {
        let at = live.find(name).unwrap_or_else(|| panic!("{name} missing"));
        let head = &live[..at];
        let attr = head.rfind("#[test]").unwrap();
        assert!(
            head[attr..].contains(ignore),
            "{name} must carry the spec #[ignore] reason"
        );
    }
    for doc in ["01-budgets-edge", "02-w2-wiring", "03-w3", "W4", "inbound_flow"] {
        assert!(src.contains(doc), "w2w3.rs docs must cite {doc}");
    }
    // Every test fn in the live module is ignored: exactly the three.
    assert_eq!(live.matches("#[test]").count(), 3);
    assert_eq!(live.matches(ignore).count(), 3);
}

// ---------- CR-190: settle-stable process reading ----------

/// The combined process verdict of one W3 case: `settle_process_violations`
/// plus `leak_violations` with `after.processes` = the last reading (the
/// baseline when there is no reading). Threads and RSS are kept equal so
/// only process lines show.
fn process_verdict(base: u64, readings: &[u64]) -> Vec<String> {
    let b = reading(40_000, 12, base);
    let after = reading(40_000, 12, readings.last().copied().unwrap_or(base));
    let mut v = settle_process_violations(base, readings);
    v.extend(leak_violations(&b, &after));
    v
}

/// A failing verdict: at least one violation, each starting
/// `leak: processes`, and exactly one in total (one cause, reported once).
fn assert_fails_once(base: u64, readings: &[u64]) {
    let v = process_verdict(base, readings);
    assert_eq!(v.len(), 1, "base {base} readings {readings:?}: want exactly one violation, got {v:?}");
    assert!(
        v.iter().all(|s| s.starts_with("leak: processes")),
        "base {base} readings {readings:?}: {v:?}"
    );
}

/// 13 readings: `head` first, then `fill` to the end.
fn readings_with(head: &[u64], fill: u64) -> Vec<u64> {
    let mut r = head.to_vec();
    r.resize(13, fill);
    r
}

#[test]
fn cr190_settle_constants_are_fixed() {
    assert_eq!(LEAK_STABLE_READINGS, 3);
    assert_eq!(LEAK_READING_EVERY, Duration::from_secs(5));
    assert_eq!(LEAK_STABLE_WINDOW, Duration::from_secs(60));
    // Unchanged by CR-190.
    assert_eq!(LEAK_SETTLE, Duration::from_secs(15));
    assert_eq!(LEAK_THREADS_TOL, 2);
    assert_eq!(LEAK_RSS_TOL_KIB, 16_384);
}

#[test]
fn cr190_leak_reading_offsets_are_15_to_75_s_every_5_s() {
    let o = leak_reading_offsets();
    assert_eq!(o.len(), 13);
    assert_eq!(o.first(), Some(&Duration::from_secs(15)));
    assert_eq!(o.last(), Some(&Duration::from_secs(75)));
    for w in o.windows(2) {
        assert_eq!(w[1] - w[0], Duration::from_secs(5), "{o:?}");
    }
    let secs: Vec<u64> = o.iter().map(Duration::as_secs).collect();
    assert_eq!(secs, (15..=75).step_by(5).collect::<Vec<u64>>());
}

#[test]
fn cr190_settle_stable_at_baseline_passes() {
    assert!(process_verdict(1, &[1; 13]).is_empty());
    assert!(settle_process_violations(1, &[1; 13]).is_empty());
    // Exactly the minimum number of readings, all at baseline.
    assert!(process_verdict(2, &[2, 2, 2]).is_empty());
}

#[test]
fn cr190_settle_transient_extra_row_that_ends_passes() {
    assert!(process_verdict(1, &readings_with(&[2], 1)).is_empty());
    // Gone only at the last 3 readings still passes.
    let mut r = vec![2u64; 10];
    r.extend([1, 1, 1]);
    assert!(process_verdict(1, &r).is_empty(), "{r:?}");
}

#[test]
fn cr190_settle_extra_row_that_never_ends_fails() {
    assert_fails_once(1, &[2; 13]);
    // Reported by leak_violations as "1 -> 2"; the settle rule adds nothing.
    assert!(settle_process_violations(1, &[2; 13]).is_empty());
    let v = process_verdict(1, &[2; 13]);
    assert_eq!(v, ["leak: processes 1 -> 2"]);
    // Growing over the readings fails too.
    assert_fails_once(1, &[1, 1, 2, 2, 3, 3, 3, 3, 3, 3, 3, 3, 3]);
}

#[test]
fn cr190_settle_flipping_count_fails_even_when_last_is_baseline() {
    let r = readings_with(&[1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 1, 2, 1], 1);
    assert_eq!(r.last(), Some(&1));
    assert_fails_once(1, &r);
    let sv = settle_process_violations(1, &r);
    assert_eq!(sv.len(), 1);
    // The violation lists every reading.
    assert!(sv[0].contains("1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 1, 2, 1"), "{sv:?}");
}

#[test]
fn cr190_settle_only_two_trailing_equal_fails() {
    let mut r = vec![2u64; 11];
    r.extend([1, 1]);
    assert_eq!(r, [2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 1, 1]);
    assert_fails_once(1, &r);
    assert_eq!(settle_process_violations(1, &r).len(), 1);
}

#[test]
fn cr190_settle_count_below_baseline_fails() {
    let r = readings_with(&[1], 0);
    assert_fails_once(1, &r);
    assert_eq!(process_verdict(1, &r), ["leak: processes 1 -> 0"]);
    // Below baseline in the middle, then back: the trailing 3 are what counts.
    assert!(process_verdict(1, &readings_with(&[0, 0], 1)).is_empty());
    // Below baseline inside the last 3 fails although the last equals base.
    let mut r2 = vec![1u64; 11];
    r2.extend([0, 1]);
    assert_fails_once(1, &r2);
}

#[test]
fn cr190_settle_fewer_than_three_readings_fails() {
    for r in [&[][..], &[1][..], &[1, 1][..]] {
        assert_fails_once(1, r);
        let sv = settle_process_violations(1, r);
        assert_eq!(sv.len(), 1, "{r:?}");
        assert!(sv[0].starts_with("leak: processes"), "{sv:?}");
    }
}

#[test]
fn cr190_settle_violation_text_lists_every_reading() {
    let r = [3u64, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 1];
    let sv = settle_process_violations(1, &r);
    assert_eq!(sv.len(), 1);
    assert!(sv[0].starts_with("leak: processes"));
    for n in r {
        assert!(sv[0].contains(&n.to_string()), "{n} missing in {sv:?}");
    }
}

#[test]
fn cr190_count_top_processes_counts_adapter_plus_cat_as_two() {
    let top = "UID PID PPID C STIME TTY TIME CMD\n\
root 4100 4080 0 03:00 ? 00:00:01 /usr/local/bin/toolaah-ai-adapter --config /etc/toolaah/site.toml\n\
root 4200 4100 0 03:01 ? 00:00:00 cat /proc/1/status\n";
    assert_eq!(count_top_processes(top), Ok(2));
}

#[test]
fn cr190_settle_rule_feeds_all_violations_once() {
    // live_w3 pushes the settle violations into c.violations and sets
    // after.processes to the last reading: one failure, one line.
    let r = [1u64, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 1, 1];
    let mut c = good_case();
    c.after.processes = *r.last().unwrap();
    c.violations.extend(settle_process_violations(c.base.processes, &r));
    let v = c.all_violations("w3 hang");
    assert_eq!(v.len(), 1, "{v:?}");
    assert!(v[0].starts_with("w3 hang: leak: processes"), "{v:?}");

    let mut ok = good_case();
    ok.violations.extend(settle_process_violations(ok.base.processes, &[1; 13]));
    assert!(ok.all_violations("w3 hang").is_empty());
}
