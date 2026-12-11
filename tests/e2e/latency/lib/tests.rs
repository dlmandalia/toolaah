#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]

use super::hops::budget_sum;
use super::*;

const S: u64 = 1_000_000; // one second in µs

fn code() -> Gate {
    gate_for(LatencyPath::Code)
}

/// 189 values at 1 s then 11 at `tail_us`: the nearest-rank p95 of 200
/// (rank 190) is `tail_us`.
fn with_p95(tail_us: u64) -> Vec<u64> {
    let mut v = vec![S; 189];
    v.extend(std::iter::repeat_n(tail_us, 11));
    v
}

fn sample(path: LatencyPath, id: &str, t: [Option<i64>; POINTS]) -> Sample {
    let mut s = Sample::new(path, id);
    for (i, p) in t.iter().enumerate() {
        if let Some(us) = p {
            s = s.with_point(i, *us);
        }
    }
    s
}

fn complete(id: &str, e2e_us: i64) -> Sample {
    Sample::new(LatencyPath::Code, id)
        .with_point(0, 1_000)
        .with_point(7, 1_000 + e2e_us)
}

#[test]
fn nearest_rank_percentiles_on_known_sets() {
    let h = Histogram::from_us((1..=200u64).rev());
    assert_eq!(h.n(), 200);
    assert_eq!(h.p50(), Some(100));
    assert_eq!(h.p95(), Some(190));
    assert_eq!(h.p99(), Some(198));
    assert_eq!(h.min(), Some(1));
    assert_eq!(h.max(), Some(200));
    assert_eq!(h.percentile(0), Some(1), "rank is at least 1");
    assert_eq!(h.percentile(1_000), Some(200));
    assert_eq!(h.values().first(), Some(&1), "values are kept sorted");

    let thousand: Vec<u64> = (1..=1_000).collect();
    assert_eq!(nearest_rank(&thousand, 999), Some(999), "p99.9");

    let one = Histogram::from_us([42]);
    assert_eq!((one.p50(), one.p95(), one.p99()), (Some(42), Some(42), Some(42)));

    let empty = Histogram::from_us(Vec::<u64>::new());
    assert!(empty.is_empty());
    assert_eq!((empty.p50(), empty.p95(), empty.max()), (None, None, None));
    assert_eq!(nearest_rank(&[], 500), None);
}

#[test]
fn min_samples_199_fails_200_passes() {
    assert_eq!((MIN_N_P95, MIN_N_P99), (200, 1_000));
    let r = evaluate_latencies(&code(), &vec![S; 199], 0, 0);
    assert!(!r.pass());
    assert!(r.failures.contains(&GateFailure::TooFewSamples { n: 199, min: 200 }));

    let r = evaluate_latencies(&code(), &vec![S; 200], 0, 0);
    assert!(r.pass(), "{:?}", r.failures);
    assert_eq!(r.n, 200);
    assert_eq!(r.p50_ms(), Some(1_000));
    assert_eq!(r.p95_ms(), Some(1_000));

    let empty = evaluate_latencies(&code(), &[], 0, 0);
    assert!(!empty.pass(), "no samples never passes");
    assert_eq!(empty.p95_us, None);
}

#[test]
fn p95_limit_is_inclusive_and_rounds_up_to_the_ms() {
    let at = evaluate_latencies(&code(), &with_p95(6 * S), 0, 0);
    assert_eq!(at.p95_us, Some(6 * S));
    assert!(at.pass(), "p95 == 6 s passes: {:?}", at.failures);

    let over = evaluate_latencies(&code(), &with_p95(6 * S + 1), 0, 0);
    assert!(!over.pass(), "6 s + 1 µs fails");
    assert!(over.failures.contains(&GateFailure::P95OverLimit {
        p95_us: 6 * S + 1,
        limit_ms: 6_000
    }));
    assert_eq!(over.p95_ms(), Some(6_001), "ms rounded up, never down");
    assert_eq!((ms_ceil(0), ms_ceil(1), ms_ceil(1_000), ms_ceil(1_001)), (0, 1, 1, 2));
}

#[test]
fn max_reply_60_s_is_exclusive() {
    let mut v = vec![S; 200];
    v[17] = 60 * S - 1;
    let r = evaluate_latencies(&code(), &v, 0, 0);
    assert!(r.pass(), "59.999999 s is under the max: {:?}", r.failures);

    v[17] = 60 * S;
    let r = evaluate_latencies(&code(), &v, 0, 0);
    assert!(!r.pass(), "max reply must be < 60 s");
    assert!(r.failures.contains(&GateFailure::MaxReplyReached {
        max_us: 60 * S,
        limit_ms: 60_000
    }));
    assert_eq!(r.p95_ms(), Some(1_000), "one outlier does not move p95");
    assert_eq!(r.max_ms(), Some(60_000));
}

#[test]
fn incomplete_samples_fail_the_gate_and_are_never_dropped() {
    let no_reply = Sample::new(LatencyPath::Code, "m-x").with_point(0, 5);
    assert_eq!(no_reply.e2e_us(), Err(SampleError::MissingT7));
    let no_start = Sample::new(LatencyPath::Code, "m-y").with_point(7, 5);
    assert_eq!(no_start.e2e_us(), Err(SampleError::MissingT0));
    let back = Sample::new(LatencyPath::Code, "m-z")
        .with_point(0, 900)
        .with_point(7, 100);
    assert_eq!(back.e2e_us(), Err(SampleError::Backwards { t0: 900, t7: 100 }));
    assert_eq!(complete("m-ok", 2_500).e2e_us(), Ok(2_500));

    let mut rec = Recorder::new();
    for i in 0..200 {
        rec.record_sample(complete(&format!("m-{i}"), 1_000_000));
    }
    let clean = rec.report(LatencyPath::Code);
    assert!(clean.pass(), "{:?}", clean.failures);

    rec.record_sample(no_reply);
    rec.record_sample(back);
    rec.record_incomplete(LatencyPath::Code);
    rec.record_span(LatencyPath::Code, 10, 5);
    let r = rec.report(LatencyPath::Code);
    assert_eq!(r.n, 200);
    assert_eq!(r.incomplete, 4);
    assert!(!r.pass());
    assert!(r.failures.contains(&GateFailure::Incomplete { count: 4 }));
    assert_eq!(rec.report(LatencyPath::File).n, 0, "paths stay separate");
}

#[test]
fn p99_is_indicative_below_1000_samples() {
    let r = evaluate_latencies(&code(), &vec![S; 999], 0, 0);
    assert!(r.p99_indicative);
    assert_eq!(r.p99_us, Some(S));
    let r = evaluate_latencies(&code(), &vec![S; 1_000], 0, 0);
    assert!(!r.p99_indicative);
    assert!(Histogram::from_us(vec![1; 999]).p99_indicative());
    assert!(!Histogram::from_us(vec![1; 1_000]).p99_indicative());
}

#[test]
fn hop_histograms_skip_only_the_hops_a_sample_cannot_measure() {
    assert_eq!(budget_sum(&CODE_HOP_BUDGET_MS), 2_550);
    assert_eq!(budget_sum(&CLOUD_HOP_BUDGET_MS), 8_000);
    assert_eq!(CODE_HOP_BUDGET_MS[3], 0, "code path has no AI hop");
    assert_eq!((HOPS, HOP_NAMES[0], HOP_NAMES[6]), (7, "t0-t1", "t6-t7"));

    let p = LatencyPath::Code;
    let full = [0, 10_000, 30_000, 60_000, 60_000, 100_000, 105_000, 205_000].map(Some);
    let mut no_t3 = full;
    no_t3[3] = None;
    let mut skew = full;
    skew[5] = Some(50_000); // t5 < t4: per-host clocks
    let samples = [
        sample(p, "a", full),
        sample(p, "b", no_t3),
        sample(p, "c", skew),
    ];
    assert_eq!(samples[0].hop_us(6), Some(100_000));
    assert_eq!(samples[1].hop_us(2), None);
    assert_eq!(samples[2].hop_us(4), None);
    assert_eq!(samples[0].hop_us(7), None, "only 7 hops");
    assert_eq!(samples[2].e2e_us(), Ok(205_000), "e2e is t7 - t0 only");

    let h = HopHistograms::from_samples(&samples);
    assert_eq!(h.hops[0].n(), 3);
    assert_eq!((h.hops[2].n(), h.skipped[2]), (2, 1));
    assert_eq!((h.hops[3].n(), h.skipped[3]), (2, 1));
    assert_eq!((h.hops[4].n(), h.skipped[4]), (2, 1));
    assert_eq!(h.hops[5].n(), 3);
    assert_eq!(h.skipped[0], 0);
    assert_eq!(h.hops[3].max(), Some(0));
    assert_eq!(h.hops[6].p50(), Some(100_000));

    let mut rec = Recorder::new();
    for s in samples {
        rec.record_sample(s);
    }
    assert_eq!(rec.hops(p), h, "recorder keeps samples for hop histograms");
    assert_eq!(rec.hops(LatencyPath::File).hops[0].n(), 0);
}

#[test]
fn gate_table_matches_the_lld() {
    let g = code();
    assert_eq!(
        (g.p95_limit_ms, g.budget_ms, g.max_exclusive_ms, g.min_n),
        (6_000, Some(2_550), Some(60_000), 200)
    );
    let f = gate_for(LatencyPath::File);
    assert_eq!((f.p95_limit_ms, f.max_exclusive_ms, f.min_n), (15_000, Some(60_000), 200));
    let c = gate_for(LatencyPath::Cloud);
    assert_eq!((c.p95_limit_ms, c.max_exclusive_ms), (8_000, Some(60_000)));
    let s = gate_for(LatencyPath::UiSave);
    assert_eq!((s.p95_limit_ms, s.budget_ms, s.max_exclusive_ms), (300, Some(240), None));
    let r = gate_for(LatencyPath::Reallot);
    assert_eq!((r.p95_limit_ms, r.budget_ms), (1_500, Some(680)));
    assert_eq!(gate_for(LatencyPath::Dashboard).p95_limit_ms, 1_000);
    for p in LatencyPath::ALL {
        assert_eq!(gate_for(p).path, p);
        assert_eq!(gate_for(p).min_n, 200);
        assert_eq!(LatencyPath::parse(p.as_str()), Some(p));
        assert_eq!(p.is_wa(), gate_for(p).max_exclusive_ms.is_some());
    }
    assert_eq!(LatencyPath::Code.as_str(), "code");
    assert_eq!(LatencyPath::File.as_str(), "file");
    assert!(LatencyPath::File.is_wa() && !LatencyPath::UiSave.is_wa());
    assert_eq!(LatencyPath::parse("Code"), None);
    assert_eq!(LatencyPath::parse(""), None);
}

#[test]
fn over_budget_is_reported_but_does_not_fail() {
    let r = evaluate_latencies(&code(), &vec![3 * S; 200], 0, 0);
    assert!(r.over_budget, "3 s p95 is over the 2,550 ms hop budget");
    assert!(r.pass(), "budget is PROVISIONAL; only the 6 s p95 gates");
    let r = evaluate_latencies(&code(), &vec![2_550_000; 200], 0, 0);
    assert!(!r.over_budget, "budget is inclusive");
}

#[test]
fn summary_json_shape_and_checker() {
    let commit = "0123456789abcdef0123456789abcdef01234567";
    let digests = vec![format!("ghcr.io/x/toolaah-core@sha256:{}", "a".repeat(64))];
    let ok = evaluate_latencies(&code(), &vec![S; 200], 0, 0);
    let s = Summary::from_reports("U3.02a", commit, &digests, std::slice::from_ref(&ok));
    assert!(s.pass);
    assert_eq!(s.unit, "U3.02a");
    assert_eq!(s.numbers.get("code_n"), Some(&200));
    assert_eq!(s.numbers.get("code_incomplete"), Some(&0));
    assert_eq!(s.numbers.get("code_p50_ms"), Some(&1_000));
    assert_eq!(s.numbers.get("code_p95_ms"), Some(&1_000));
    assert_eq!(s.numbers.get("code_p99_indicative"), Some(&1));
    assert_eq!(s.numbers.get("code_max_ms"), Some(&1_000));

    let json = s.to_json();
    let req = ["code_n", "code_p95_ms"];
    assert_eq!(check_summary(&json, "U3.02a", &req), Ok(()));
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["pass"], serde_json::Value::Bool(true));

    let bad = |edit: &dyn Fn(&mut serde_json::Value)| {
        let mut v: serde_json::Value = serde_json::from_str(&json).unwrap();
        edit(&mut v);
        check_summary(&v.to_string(), "U3.02a", &req)
    };
    assert!(bad(&|v| { v.as_object_mut().unwrap().remove("numbers"); }).is_err());
    assert!(bad(&|v| v["image_digests"] = serde_json::json!([])).is_err());
    assert!(bad(&|v| v["image_digests"] = serde_json::json!(["latest"])).is_err());
    assert!(bad(&|v| v["commit"] = serde_json::json!("0123abc")).is_err());
    assert!(bad(&|v| v["commit"] = serde_json::json!(commit.to_uppercase())).is_err());
    assert!(bad(&|v| v["pass"] = serde_json::json!("true")).is_err());
    assert!(bad(&|v| v["unit"] = serde_json::json!("U3.02b")).is_err());
    assert!(bad(&|v| { v["numbers"].as_object_mut().unwrap().remove("code_p95_ms"); }).is_err());
    assert!(bad(&|v| v["numbers"]["code_n"] = serde_json::json!(-1)).is_err());
    assert!(bad(&|v| v["numbers"]["code_n"] = serde_json::json!("200")).is_err());
    assert!(check_summary("not json", "U3.02a", &req).is_err());
    assert!(check_summary("[]", "U3.02a", &[]).is_err());

    let none = Summary::from_reports("U3.02a", commit, &digests, &[]);
    assert!(!none.pass, "nothing measured never passes");
    let failing = evaluate_latencies(&code(), &vec![S; 199], 0, 0);
    let mixed = Summary::from_reports("U3.02a", commit, &digests, &[ok, failing]);
    assert!(!mixed.pass, "one failing path fails the unit");
}
