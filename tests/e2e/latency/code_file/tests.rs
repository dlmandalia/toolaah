#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]

use std::collections::BTreeSet;
use std::path::PathBuf;

use super::super::lib::{
    CODE_HOP_BUDGET_MS, GateFailure, LatencyPath, Recorder, Sample, check_summary,
};
use super::driver::{DriveError, PathDriver};
use super::sample_timings::{SAMPLE_N, SampleTimings, sample_from_hops};
use super::suite::{REQUIRED_NUMBERS, UNIT, run_code_file, run_path, summary};

const SEED: u64 = 0x5EED_0302;
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

fn digests() -> Vec<String> {
    vec![format!("ghcr.io/x/toolaah-core@sha256:{}", "b".repeat(64))]
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

/// AT-NFR-1-a (NFR-1; 04-lld/03-w3.md §3 U3.02a): code and file paths,
/// n >= 200, p50/p95 reported, code p95 <= 6 s, file p95 <= 15 s, every
/// reply < 60 s, per-hop histograms within the code hop budget (2,550 ms).
#[test]
fn at_nfr_1_a() {
    const { assert!(SAMPLE_N >= 200) };
    let run = run_code_file(&mut SampleTimings::new(SEED), SAMPLE_N).unwrap();
    for (path, r, limit_ms) in [
        (LatencyPath::Code, &run.code.report, 6_000),
        (LatencyPath::File, &run.file.report, 15_000),
    ] {
        assert_eq!(r.path, path);
        assert_eq!((r.n, r.incomplete, r.wrong_path), (SAMPLE_N, 0, 0));
        assert!(r.pass() && r.failures.is_empty(), "{path:?}: {:?}", r.failures);
        let (p50, p95) = (r.p50_ms().unwrap(), r.p95_ms().unwrap());
        assert!(p50 > 0 && p50 <= p95, "{path:?}: p50 {p50} p95 {p95}");
        assert!(p95 <= limit_ms, "{path:?}: p95 {p95} ms > {limit_ms}");
        assert!(r.max_ms().unwrap() < 60_000);
        assert!(r.p99_indicative, "n < 1,000: p99 indicative only");
    }
    assert!(!run.code.report.over_budget, "sample code timings fit 2,550 ms");

    let hops = &run.code.hops;
    for h in 0..7 {
        assert_eq!(hops.hops[h].n(), SAMPLE_N, "hop {h}");
        assert_eq!(hops.skipped[h], 0);
        assert!(hops.hops[h].p95().unwrap() <= CODE_HOP_BUDGET_MS[h] * 1_000, "hop {h}");
    }
    assert_eq!(hops.hops[3].max(), Some(0), "code path spends nothing in AI");
    assert!(run.file.hops.hops[3].p50().unwrap() > 0, "file path extracts in t3-t4");

    let s = summary(&run, COMMIT, &digests());
    assert!(s.pass);
    assert_eq!(s.unit, UNIT);
    assert_eq!(UNIT, "U3.02a");
    assert_eq!(check_summary(&s.to_json(), UNIT, &REQUIRED_NUMBERS), Ok(()));
    assert_eq!(s.numbers["code_n"], SAMPLE_N as u64);
    assert_eq!(s.numbers["file_n"], SAMPLE_N as u64);
    assert_eq!(s.numbers["code_p95_ms"], run.code.report.p95_ms().unwrap());
}

/// AT-NFR-2-a (NFR-2): the shared harness gates UI save p95 <= 300 ms,
/// re-allot shown p95 <= 1.5 s and dashboard p95 <= 1 s on spans, for the
/// U3.02c suites and the UI flows. Sample spans defined here.
#[test]
fn at_nfr_2_a() {
    let mut rec = Recorder::new();
    let ms = 1_000i64;
    for i in 0..200i64 {
        let start = 1_000_000 + i * 10_000_000;
        rec.record_span(LatencyPath::UiSave, start, start + (100 + i % 140) * ms);
        rec.record_span(LatencyPath::Reallot, start, start + (400 + i % 300) * ms);
        rec.record_span(LatencyPath::Dashboard, start, start + (300 + i % 500) * ms);
    }
    for (path, limit) in [
        (LatencyPath::UiSave, 300),
        (LatencyPath::Reallot, 1_500),
        (LatencyPath::Dashboard, 1_000),
    ] {
        let r = rec.report(path);
        assert_eq!(r.n, 200, "{path:?}");
        assert!(r.pass(), "{path:?}: {:?}", r.failures);
        assert!(r.p95_ms().unwrap() <= limit);
    }
    assert!(!rec.report(LatencyPath::UiSave).over_budget, "save p95 <= 240 ms budget");

    let mut slow = Recorder::new();
    for i in 0..200i64 {
        let d = if i < 189 { 100 } else { 301 };
        slow.record_span(LatencyPath::UiSave, i * 1_000_000, i * 1_000_000 + d * ms);
    }
    let r = slow.report(LatencyPath::UiSave);
    assert!(!r.pass(), "save p95 301 ms breaches NFR-2");
    assert!(r.failures.contains(&GateFailure::P95OverLimit {
        p95_us: 301_000,
        limit_ms: 300
    }));
}

/// Wraps the sample driver: every 50th message gets no reply.
struct Flaky(SampleTimings);
impl PathDriver for Flaky {
    fn drive(&mut self, path: LatencyPath, seq: usize) -> Result<Sample, DriveError> {
        let s = self.0.drive(path, seq)?;
        if seq % 50 == 49 {
            return Err(DriveError::Timeout { msg_id: s.msg_id });
        }
        Ok(s)
    }
}

/// Answers every request with a file-path sample.
struct Mislabel(SampleTimings);
impl PathDriver for Mislabel {
    fn drive(&mut self, _path: LatencyPath, seq: usize) -> Result<Sample, DriveError> {
        self.0.drive(LatencyPath::File, seq)
    }
}

#[test]
fn suite_counts_timeouts_and_wrong_paths_and_stops_on_unsupported() {
    let run = run_path(&mut Flaky(SampleTimings::new(SEED)), LatencyPath::Code, SAMPLE_N).unwrap();
    let r = &run.report;
    assert_eq!((r.n, r.incomplete), (196, 4));
    assert!(!r.pass());
    assert!(r.failures.contains(&GateFailure::Incomplete { count: 4 }));
    assert!(r.failures.contains(&GateFailure::TooFewSamples { n: 196, min: 200 }));

    let run = run_path(&mut Mislabel(SampleTimings::new(SEED)), LatencyPath::Code, SAMPLE_N).unwrap();
    assert_eq!((run.report.n, run.report.wrong_path), (0, SAMPLE_N));
    assert!(run.report.failures.contains(&GateFailure::WrongPath { count: SAMPLE_N }));
    assert!(!run.report.pass());

    let mut d = SampleTimings::new(SEED);
    assert_eq!(
        d.drive(LatencyPath::Cloud, 0),
        Err(DriveError::Unsupported(LatencyPath::Cloud))
    );
    assert_eq!(
        run_path(&mut d, LatencyPath::Dashboard, SAMPLE_N),
        Err(DriveError::Unsupported(LatencyPath::Dashboard))
    );

    let failed = run_code_file(&mut Flaky(SampleTimings::new(SEED)), SAMPLE_N).unwrap();
    assert!(!summary(&failed, COMMIT, &digests()).pass, "a failing path fails the unit");
}

#[test]
fn sample_timings_are_deterministic_ordered_and_unique() {
    let take = |seed: u64, path: LatencyPath| -> Vec<Sample> {
        let mut d = SampleTimings::new(seed);
        (0..SAMPLE_N).map(|i| d.drive(path, i).unwrap()).collect()
    };
    let a = take(SEED, LatencyPath::Code);
    assert_eq!(a, take(SEED, LatencyPath::Code), "same seed, same timings");
    assert_ne!(a, take(SEED + 1, LatencyPath::Code), "seed matters");

    let ids: BTreeSet<&str> = a.iter().map(|s| s.msg_id.as_str()).collect();
    assert_eq!(ids.len(), SAMPLE_N, "msg ids are unique");
    for s in a.iter().chain(&take(SEED, LatencyPath::File)) {
        assert!(s.t.iter().all(Option::is_some), "{}: all eight points", s.msg_id);
        let t: Vec<i64> = s.t.iter().flatten().copied().collect();
        assert!(t.windows(2).all(|w| w[0] <= w[1]), "{}: ordered", s.msg_id);
    }
    for s in &a {
        assert_eq!(s.path, LatencyPath::Code);
        assert!(s.e2e_us().unwrap() <= 2_550_000, "{}", s.msg_id);
    }
    let distinct: BTreeSet<u64> = a.iter().map(|s| s.e2e_us().unwrap()).collect();
    assert!(distinct.len() > SAMPLE_N / 2, "timings vary");

    let s = sample_from_hops(LatencyPath::File, "f-1", 7, [1, 2, 3, 4, 5, 6, 7]);
    assert_eq!((s.path, s.msg_id.as_str()), (LatencyPath::File, "f-1"));
    assert_eq!(s.t[0], Some(7));
    assert_eq!(s.e2e_us(), Ok(28_000));
    assert_eq!(s.hop_us(3), Some(4_000));
}

/// U3.02a evidence (04-lld/03-w3.md §1.3): linux.log, windows.log and a
/// complete, green summary.json from the real PC-stack run. Red until that
/// run commits `evidence/U3.02a/`.
#[test]
#[ignore = "needs U3.02a PC-stack evidence after U2.00"]
#[allow(non_snake_case)]
fn U3_02a_evidence_summary_json_complete() {
    let dir = repo_root().join("evidence").join("U3.02a");
    for f in ["linux.log", "windows.log", "summary.json"] {
        let len = std::fs::metadata(dir.join(f))
            .unwrap_or_else(|e| panic!("evidence/U3.02a/{f}: {e}"))
            .len();
        assert!(len > 0, "evidence/U3.02a/{f} is empty");
    }
    let text = std::fs::read_to_string(dir.join("summary.json")).unwrap();
    check_summary(&text, UNIT, &REQUIRED_NUMBERS)
        .unwrap_or_else(|errs| panic!("summary.json: {errs:?}"));
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["pass"], serde_json::Value::Bool(true), "run green");
    let n = |k: &str| v["numbers"][k].as_u64().unwrap();
    assert!(n("code_n") >= 200 && n("file_n") >= 200, "n >= 200 per path");
    assert!(n("code_p50_ms") <= n("code_p95_ms"));
    assert!(n("file_p50_ms") <= n("file_p95_ms"));
    assert!(n("code_p95_ms") <= 6_000, "code p95 6 s");
    assert!(n("file_p95_ms") <= 15_000, "file p95 15 s");
}
