//! U3.02c holdout tests (red first). Timings are the sample sets in
//! `samples.rs`, built so their nearest-rank percentiles equal the LLD
//! targets; the real PC-stack samples replace them after U2.00.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]

use super::json::{self, Json};
use super::samples::{self, N};
use super::*;
use std::path::PathBuf;

// ---------- fixtures ----------

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

fn digest(c: char) -> String {
    format!("sha256:{}", c.to_string().repeat(64))
}

/// The nominal run: every flow exactly at its LLD targets.
fn clean() -> RunInput {
    RunInput {
        commit: COMMIT.to_string(),
        image_digests: vec![digest('a'), digest('b')],
        save_us: samples::set(&samples::SAVE),
        reallot: samples::reallot_nominal(),
        dashboard_us: samples::set(&samples::DASHBOARD),
    }
}

fn with_anchor(base: &samples::Anchors, rank: usize, value: u64) -> Vec<u64> {
    let mut a = *base;
    let slot = a.iter_mut().find(|(r, _)| *r == rank).unwrap();
    slot.1 = value;
    samples::set(&a)
}

fn pct(n: u64, p50: u64, p95: u64, p99: u64, max: u64) -> Percentiles {
    Percentiles {
        n,
        p50_us: p50,
        p95_us: p95,
        p99_us: p99,
        max_us: max,
    }
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

// ---------- AT ----------

/// AT-NFR-2-a (02-prd NFR-2, "load test meets all 3"; 03-w3 §3 numbers):
/// a run exactly at the LLD targets passes every gate and reports the
/// numbers the LLD states: save 80/240/300, re-allot 200/680/1300 with hop
/// p95s 50/50/300/250/30 (sum 680), dashboard 300/1000/1500.
#[test]
fn at_nfr_2_a() {
    let r = evaluate(&clean());
    assert!(r.pass, "nominal run must pass: {:?}", r.reasons);
    assert!(r.reasons.is_empty(), "{:?}", r.reasons);

    assert_eq!(r.save.flow, Flow::Save);
    assert!(r.save.pass);
    assert_eq!(r.save.stats, pct(200, 80_000, 240_000, 300_000, 800_000));

    assert!(r.reallot.pass);
    assert_eq!(
        r.reallot.stats,
        pct(200, 200_000, 680_000, 1_300_000, 2_000_000)
    );
    assert_eq!(
        r.reallot.hop_p95_us,
        [50_000, 50_000, 300_000, 250_000, 30_000]
    );
    assert_eq!(r.reallot.hop_p95_sum_us, REALLOT_EXPECTED_HOP_SUM_US);

    assert_eq!(r.dashboard.flow, Flow::Dashboard);
    assert!(r.dashboard.pass);
    assert_eq!(
        r.dashboard.stats,
        pct(200, 300_000, 1_000_000, 1_500_000, 2_500_000)
    );
    assert_eq!(r.commit, COMMIT);
    assert_eq!(r.image_digests, vec![digest('a'), digest('b')]);
}

// ---------- percentiles ----------

/// Nearest rank, rank = ceil(permille * n / 1000) (min 1), any input order,
/// no interpolation; empty input is all zeros and does not panic.
#[test]
fn percentiles_nearest_rank() {
    assert_eq!(percentiles(&[]), Percentiles::default());
    assert_eq!(percentiles(&[7]), pct(1, 7, 7, 7, 7));
    assert_eq!(percentiles(&[3, 1, 2]), pct(3, 2, 3, 3, 3));
    let ten: Vec<u64> = (1..=10).rev().map(|v| v * 10).collect();
    assert_eq!(percentiles(&ten), pct(10, 50, 100, 100, 100));
    let two_hundred: Vec<u64> = samples::scatter(&(1..=200).collect::<Vec<u64>>());
    assert_eq!(percentiles(&two_hundred), pct(200, 100, 190, 198, 200));
    let thousand: Vec<u64> = (1..=1000).rev().collect();
    assert_eq!(percentiles(&thousand), pct(1000, 500, 950, 990, 1000));
    // Ties and a huge outlier: no averaging, no overflow.
    let mut ties = vec![5u64; 199];
    ties.push(u64::MAX);
    assert_eq!(percentiles(&ties), pct(200, 5, 5, 5, u64::MAX));
}

// ---------- save ----------

/// Save limits are inclusive: p95 = 240 ms and p99 = 300 ms pass (nominal);
/// one µs over either fails with the exact reason and nothing else.
#[test]
fn save_limits_inclusive_p95_p99() {
    let mut input = clean();
    input.save_us = with_anchor(&samples::SAVE, 190, 240_001);
    let r = evaluate(&input);
    assert!(!r.pass && !r.save.pass);
    assert_eq!(
        r.reasons,
        vec![Reason::P95Over {
            flow: Flow::Save,
            p95_us: 240_001,
            limit_us: SAVE_P95_US
        }]
    );

    let mut input = clean();
    input.save_us = with_anchor(&samples::SAVE, 198, 300_001);
    let r = evaluate(&input);
    assert!(!r.pass && !r.save.pass);
    assert_eq!(r.save.stats.p95_us, 240_000, "p95 still in budget");
    assert_eq!(
        r.reasons,
        vec![Reason::P99Over {
            flow: Flow::Save,
            p99_us: 300_001,
            limit_us: SAVE_P99_US
        }]
    );
}

/// One sample above the hard cap fails the run even when every percentile
/// is in budget (n = 200: the top sample moves no percentile). A sample
/// exactly at the cap passes.
#[test]
fn hard_caps_fail_on_one_outlier() {
    // Save: 1.5 s.
    let mut input = clean();
    input.save_us = with_anchor(&samples::SAVE, 200, SAVE_HARD_US);
    assert!(evaluate(&input).pass, "save max == hard cap passes");
    input.save_us = with_anchor(&samples::SAVE, 200, SAVE_HARD_US + 1);
    let r = evaluate(&input);
    assert_eq!(r.save.stats.p99_us, 300_000);
    assert_eq!(
        r.reasons,
        vec![Reason::HardOver {
            flow: Flow::Save,
            max_us: 1_500_001,
            limit_us: SAVE_HARD_US
        }]
    );

    // Dashboard: 3 s.
    let mut input = clean();
    input.dashboard_us = with_anchor(&samples::DASHBOARD, 200, DASHBOARD_HARD_US);
    assert!(evaluate(&input).pass, "dashboard max == hard cap passes");
    input.dashboard_us = with_anchor(&samples::DASHBOARD, 200, DASHBOARD_HARD_US + 1);
    let r = evaluate(&input);
    assert!(!r.dashboard.pass && r.save.pass && r.reallot.pass);
    assert_eq!(
        r.reasons,
        vec![Reason::HardOver {
            flow: Flow::Dashboard,
            max_us: 3_000_001,
            limit_us: DASHBOARD_HARD_US
        }]
    );

    // Re-allot: 3 s end to end, one sample of 200.
    let row = [50_000, 50_000, 300_000, 250_000, 50_000];
    let mut rows = vec![row; N];
    rows[0] = [50_000, 50_000, 2_650_000, 250_000, 0];
    let mut input = clean();
    input.reallot = samples::points(&rows);
    assert!(evaluate(&input).pass, "re-allot max == 3 s passes");
    rows[0] = [50_000, 50_000, 2_650_001, 250_000, 0];
    input.reallot = samples::points(&rows);
    let r = evaluate(&input);
    assert_eq!(r.reallot.stats.p95_us, 700_000);
    assert_eq!(
        r.reasons,
        vec![Reason::HardOver {
            flow: Flow::Reallot,
            max_us: 3_000_001,
            limit_us: REALLOT_HARD_US
        }]
    );
}

// ---------- re-allot ----------

/// Hops come from the G7 points in clock order; equal points are a valid
/// 0 µs hop; the first hop that goes backwards is the one reported.
#[test]
fn reallot_hops_from_clock_points() {
    let p = ReallotPoints {
        t_commit_us: 10_000_000,
        t_pickup_us: 10_050_000,
        t_solve0_us: 10_100_000,
        t_solve1_us: 10_400_000,
        t_alloc_commit_us: 10_650_000,
        t_visible_us: 10_680_000,
    };
    assert_eq!(
        reallot_hops(0, &p),
        Ok(ReallotHops {
            pickup_us: 50_000,
            snapshot_us: 50_000,
            solve_us: 300_000,
            alloc_txn_us: 250_000,
            fanout_us: 30_000,
            total_us: 680_000,
        })
    );

    let flat = ReallotPoints {
        t_commit_us: 5,
        t_pickup_us: 5,
        t_solve0_us: 5,
        t_solve1_us: 5,
        t_alloc_commit_us: 5,
        t_visible_us: 5,
    };
    assert_eq!(reallot_hops(3, &flat), Ok(ReallotHops::default()));

    let cases = [
        (
            Hop::Pickup,
            ReallotPoints {
                t_pickup_us: p.t_commit_us - 1,
                ..p
            },
        ),
        (
            Hop::Snapshot,
            ReallotPoints {
                t_solve0_us: p.t_pickup_us - 1,
                ..p
            },
        ),
        (
            Hop::Solve,
            ReallotPoints {
                t_solve1_us: p.t_solve0_us - 1,
                ..p
            },
        ),
        (
            Hop::AllocTxn,
            ReallotPoints {
                t_alloc_commit_us: p.t_solve1_us - 1,
                ..p
            },
        ),
        (
            Hop::Fanout,
            ReallotPoints {
                t_visible_us: p.t_alloc_commit_us - 1,
                ..p
            },
        ),
    ];
    for (hop, bad) in cases {
        assert_eq!(
            reallot_hops(41, &bad),
            Err(SampleError::NonMonotonic { index: 41, hop }),
            "{hop:?}"
        );
    }
    // Two bad hops: the earlier one in clock order wins. A t_visible below
    // t_commit must not wrap around to a huge total.
    let both = ReallotPoints {
        t_pickup_us: p.t_commit_us - 1,
        t_visible_us: 0,
        ..p
    };
    assert_eq!(
        reallot_hops(7, &both),
        Err(SampleError::NonMonotonic {
            index: 7,
            hop: Hop::Pickup
        })
    );
}

/// The re-allot gate is end-to-end p95 <= 700 ms, inclusive. The hop sum
/// (sum of per-hop p95s) is reported but not gated: it can exceed the
/// end-to-end p95 when slow hops fall on different samples.
#[test]
fn reallot_p95_gate_inclusive_and_hop_sum_reported() {
    let mut input = clean();
    input.reallot = samples::reallot_constant([50_000, 50_000, 300_000, 250_000, 50_000]);
    let r = evaluate(&input);
    assert!(r.pass, "{:?}", r.reasons);
    assert_eq!(r.reallot.stats.p95_us, REALLOT_P95_US);
    assert_eq!(
        r.reallot.hop_p95_us,
        [50_000, 50_000, 300_000, 250_000, 50_000]
    );
    assert_eq!(r.reallot.hop_p95_sum_us, 700_000);

    input.reallot = samples::reallot_constant([50_000, 50_000, 300_000, 250_000, 50_001]);
    let r = evaluate(&input);
    assert!(!r.pass && !r.reallot.pass && r.save.pass && r.dashboard.pass);
    assert_eq!(
        r.reasons,
        vec![Reason::P95Over {
            flow: Flow::Reallot,
            p95_us: 700_001,
            limit_us: REALLOT_P95_US
        }]
    );

    // Slow pickup on half the samples, slow solve on the other half:
    // every total is 400 ms, but each hop's p95 is 400 ms, sum 800 ms.
    let mut rows = vec![[400_000, 0, 0, 0, 0]; N / 2];
    rows.extend(vec![[0, 0, 400_000, 0, 0]; N / 2]);
    input.reallot = samples::points(&rows);
    let r = evaluate(&input);
    assert!(r.pass, "hop sum is not gated: {:?}", r.reasons);
    assert_eq!(r.reallot.stats.p95_us, 400_000);
    assert_eq!(r.reallot.hop_p95_us, [400_000, 0, 400_000, 0, 0]);
    assert_eq!(r.reallot.hop_p95_sum_us, 800_000);
}

/// A sample whose points go backwards (clock skew, mixed clocks) is left
/// out of the stats and fails the run; the other flows are unaffected.
#[test]
fn reallot_invalid_sample_fails_run() {
    let mut input = clean();
    let p = &mut input.reallot[17];
    p.t_solve1_us = p.t_solve0_us - 1;
    let r = evaluate(&input);
    assert!(!r.pass && !r.reallot.pass);
    assert!(r.save.pass && r.dashboard.pass);
    assert_eq!(r.reallot.stats.n, 199, "invalid sample is not counted");
    assert!(
        r.reasons
            .contains(&Reason::InvalidSample(SampleError::NonMonotonic {
                index: 17,
                hop: Hop::Solve
            })),
        "{:?}",
        r.reasons
    );
    assert!(
        r.reasons.contains(&Reason::TooFewSamples {
            flow: Flow::Reallot,
            n: 199
        }),
        "{:?}",
        r.reasons
    );
}

// ---------- sample count ----------

/// n >= 200 per flow (03-w3 §3, §5). 199 fast samples fail; an empty flow
/// fails with n = 0, zero stats, and no percentile reasons; nothing panics.
#[test]
fn too_few_samples_fail() {
    let mut input = clean();
    input.save_us = vec![1_000; (MIN_SAMPLES - 1) as usize];
    let r = evaluate(&input);
    assert!(!r.pass && !r.save.pass);
    assert_eq!(
        r.reasons,
        vec![Reason::TooFewSamples {
            flow: Flow::Save,
            n: 199
        }]
    );
    input.save_us.push(1_000);
    assert!(evaluate(&input).pass, "exactly 200 samples is enough");

    let mut input = clean();
    input.dashboard_us.clear();
    let r = evaluate(&input);
    assert!(!r.pass && !r.dashboard.pass);
    assert_eq!(r.dashboard.stats, Percentiles::default());
    assert_eq!(
        r.reasons,
        vec![Reason::TooFewSamples {
            flow: Flow::Dashboard,
            n: 0
        }]
    );

    let r = evaluate(&RunInput {
        commit: COMMIT.to_string(),
        image_digests: vec![digest('c')],
        ..RunInput::default()
    });
    assert!(!r.pass);
    for flow in [Flow::Save, Flow::Reallot, Flow::Dashboard] {
        assert!(
            r.reasons.contains(&Reason::TooFewSamples { flow, n: 0 }),
            "{flow:?}: {:?}",
            r.reasons
        );
    }
    assert_eq!(r.reasons.len(), 3, "{:?}", r.reasons);
}

/// A dashboard p95 breach fails only the dashboard flow and the run; one µs
/// over 1 s is a breach.
#[test]
fn dashboard_p95_breach_fails_only_dashboard() {
    let mut input = clean();
    input.dashboard_us = with_anchor(&samples::DASHBOARD, 190, DASHBOARD_P95_US + 1);
    let r = evaluate(&input);
    assert!(!r.pass);
    assert!(r.save.pass && r.reallot.pass && !r.dashboard.pass);
    assert_eq!(
        r.reasons,
        vec![Reason::P95Over {
            flow: Flow::Dashboard,
            p95_us: 1_000_001,
            limit_us: DASHBOARD_P95_US
        }]
    );
}

// ---------- provenance and summary.json ----------

/// commit = 40 lowercase hex; >= 1 digest, each `sha256:` + 64 lowercase
/// hex. A bad value fails the run (flows still pass) and summary pass=false.
#[test]
fn provenance_rules() {
    let bad_commits = [
        String::new(),
        COMMIT[..39].to_string(),
        format!("{COMMIT}0"),
        COMMIT.to_uppercase(),
        "g123456789abcdef0123456789abcdef01234567".to_string(),
    ];
    for c in bad_commits {
        let mut input = clean();
        input.commit = c.clone();
        let r = evaluate(&input);
        assert!(!r.pass, "commit {c:?}");
        assert!(r.save.pass && r.reallot.pass && r.dashboard.pass);
        assert_eq!(r.reasons, vec![Reason::BadCommit(c.clone())]);
        let v = json::parse(&r.summary_json()).unwrap();
        assert_eq!(v.get("pass").and_then(Json::as_bool), Some(false));
    }

    let mut input = clean();
    input.image_digests.clear();
    let r = evaluate(&input);
    assert!(!r.pass);
    assert_eq!(r.reasons, vec![Reason::NoImageDigests]);

    let bad_digests = [
        format!("sha256:{}", "a".repeat(63)),
        format!("sha256:{}", "a".repeat(65)),
        format!("sha256:{}", "A".repeat(64)),
        format!("sha256:{}", "g".repeat(64)),
        format!("sha512:{}", "a".repeat(64)),
        "a".repeat(64),
        String::new(),
    ];
    for d in bad_digests {
        let mut input = clean();
        input.image_digests.push(d.clone());
        let r = evaluate(&input);
        assert!(!r.pass, "digest {d:?}");
        assert_eq!(r.reasons, vec![Reason::BadImageDigest(d.clone())]);
    }
}

/// summary.json carries unit, commit, digests (input order), pass and every
/// required number as a non-negative integer equal to the report.
#[test]
fn summary_json_shape_and_numbers() {
    let r = evaluate(&clean());
    let v = json::parse(&r.summary_json()).expect("summary.json is valid JSON");
    for key in ["unit", "commit", "image_digests", "pass", "numbers"] {
        assert!(v.get(key).is_some(), "missing {key}");
    }
    assert_eq!(v.get("unit").and_then(Json::as_str), Some(UNIT));
    assert_eq!(v.get("commit").and_then(Json::as_str), Some(COMMIT));
    let digests: Vec<&str> = v
        .get("image_digests")
        .and_then(Json::as_arr)
        .unwrap()
        .iter()
        .map(|d| d.as_str().unwrap())
        .collect();
    assert_eq!(digests, vec![digest('a'), digest('b')]);
    assert_eq!(v.get("pass").and_then(Json::as_bool), Some(true));

    let numbers = v.get("numbers").unwrap();
    let num = |k: &str| {
        numbers
            .get(k)
            .and_then(Json::as_u64)
            .unwrap_or_else(|| panic!("numbers.{k} is not a non-negative integer"))
    };
    for k in REQUIRED_NUMBER_KEYS {
        num(k);
    }
    let expect = [
        ("save_n", 200),
        ("save_p50_us", 80_000),
        ("save_p95_us", 240_000),
        ("save_p99_us", 300_000),
        ("save_max_us", 800_000),
        ("reallot_n", 200),
        ("reallot_p50_us", 200_000),
        ("reallot_p95_us", 680_000),
        ("reallot_p99_us", 1_300_000),
        ("reallot_max_us", 2_000_000),
        ("reallot_pickup_p95_us", 50_000),
        ("reallot_snapshot_p95_us", 50_000),
        ("reallot_solve_p95_us", 300_000),
        ("reallot_alloc_txn_p95_us", 250_000),
        ("reallot_fanout_p95_us", 30_000),
        ("reallot_hop_p95_sum_us", 680_000),
        ("dashboard_n", 200),
        ("dashboard_p50_us", 300_000),
        ("dashboard_p95_us", 1_000_000),
        ("dashboard_p99_us", 1_500_000),
        ("dashboard_max_us", 2_500_000),
    ];
    assert_eq!(expect.len(), REQUIRED_NUMBER_KEYS.len());
    for (k, want) in expect {
        assert_eq!(num(k), want, "numbers.{k}");
    }

    // A failing run says so in the file too.
    let mut input = clean();
    input.save_us = with_anchor(&samples::SAVE, 190, 240_001);
    let v = json::parse(&evaluate(&input).summary_json()).unwrap();
    assert_eq!(v.get("pass").and_then(Json::as_bool), Some(false));
    assert_eq!(
        v.get("numbers")
            .and_then(|n| n.get("save_p95_us"))
            .and_then(Json::as_u64),
        Some(240_001)
    );
}

/// Same samples in another order give the same report and byte-identical
/// summary.json; evaluating twice is identical (no clock, no randomness).
#[test]
fn summary_is_order_independent_and_deterministic() {
    let a = clean();
    let mut b = a.clone();
    b.save_us.sort_unstable();
    b.reallot.reverse();
    b.dashboard_us.sort_unstable_by(|x, y| y.cmp(x));
    let (ra, rb) = (evaluate(&a), evaluate(&b));
    assert_eq!(ra, rb);
    assert_eq!(ra.summary_json(), rb.summary_json());
    assert_eq!(evaluate(&a).summary_json(), ra.summary_json());
}

// ---------- evidence (red until the real PC-stack run) ----------

/// U3_02c_evidence_summary_json_complete (03-w3 §1.3): the committed
/// evidence has linux.log, windows.log and a summary.json with unit, a
/// 40-hex commit, >= 1 sha256 digest, pass = true, every required number,
/// n >= 200 per flow and the numbers inside the gate. Stays red until the
/// real run after U2.00 commits `evidence/U3.02c/`.
#[test]
#[ignore = "needs U3.02c PC-stack evidence after U2.00"]
#[allow(non_snake_case)]
fn U3_02c_evidence_summary_json_complete() {
    let dir = repo_root().join("evidence").join("U3.02c");
    for f in ["linux.log", "windows.log", "summary.json"] {
        let path = dir.join(f);
        let meta =
            std::fs::metadata(&path).unwrap_or_else(|e| panic!("{} missing: {e}", path.display()));
        assert!(meta.len() > 0, "{} is empty", path.display());
    }
    let text = std::fs::read_to_string(dir.join("summary.json")).unwrap();
    let v = json::parse(&text).expect("evidence summary.json is valid JSON");
    assert_eq!(v.get("unit").and_then(Json::as_str), Some(UNIT));
    let commit = v.get("commit").and_then(Json::as_str).expect("commit");
    assert!(is_hex(commit, 40), "commit {commit:?}");
    let digests = v
        .get("image_digests")
        .and_then(Json::as_arr)
        .expect("image_digests[]");
    assert!(!digests.is_empty(), "no image digests");
    for d in digests {
        let d = d.as_str().expect("digest string");
        let hex = d.strip_prefix("sha256:").unwrap_or("");
        assert!(is_hex(hex, 64), "digest {d:?}");
    }
    assert_eq!(v.get("pass").and_then(Json::as_bool), Some(true), "pass");
    let numbers = v.get("numbers").expect("numbers{}");
    let num = |k: &str| {
        numbers
            .get(k)
            .and_then(Json::as_u64)
            .unwrap_or_else(|| panic!("numbers.{k} missing or not an integer"))
    };
    for k in REQUIRED_NUMBER_KEYS {
        num(k);
    }
    for k in ["save_n", "reallot_n", "dashboard_n"] {
        assert!(num(k) >= MIN_SAMPLES, "{k} = {}", num(k));
    }
    assert!(num("save_p95_us") <= SAVE_P95_US);
    assert!(num("save_p99_us") <= SAVE_P99_US);
    assert!(num("save_max_us") <= SAVE_HARD_US);
    assert!(num("reallot_p95_us") <= REALLOT_P95_US);
    assert!(num("reallot_max_us") <= REALLOT_HARD_US);
    assert!(num("dashboard_p95_us") <= DASHBOARD_P95_US);
    assert!(num("dashboard_max_us") <= DASHBOARD_HARD_US);
    let hop_sum: u64 = [
        "reallot_pickup_p95_us",
        "reallot_snapshot_p95_us",
        "reallot_solve_p95_us",
        "reallot_alloc_txn_p95_us",
        "reallot_fanout_p95_us",
    ]
    .iter()
    .map(|k| num(k))
    .sum();
    assert_eq!(
        num("reallot_hop_p95_sum_us"),
        hop_sum,
        "hop sum is the sum of hop p95s"
    );
}

// ---------- prototype selectors (self-check, green on the stub) ----------

/// Every target screen and selector exists in the prototype
/// (`design/prototype/screens/index.html`), one target per flow.
#[test]
fn prototype_targets_exist() {
    let html = std::fs::read_to_string(
        repo_root()
            .join("design")
            .join("prototype")
            .join("screens")
            .join("index.html"),
    )
    .expect("prototype index.html");
    let flows: Vec<Flow> = TARGETS.iter().map(|t| t.flow).collect();
    assert_eq!(flows, vec![Flow::Save, Flow::Reallot, Flow::Dashboard]);
    for t in TARGETS {
        assert!(
            html.contains(t.screen),
            "{:?}: screen {:?}",
            t.flow,
            t.screen
        );
        for sel in [t.trigger, t.done] {
            let id = sel.strip_prefix('#').expect("id selector");
            assert!(
                html.contains(&format!("id=\"{id}\"")),
                "{:?}: selector {sel} not in prototype",
                t.flow
            );
        }
    }
}
