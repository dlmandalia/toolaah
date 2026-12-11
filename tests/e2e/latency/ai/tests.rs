//! U3.02b holdout tests (red first). Sample timings are defined here; no
//! test calls a real cloud or local model, opens a socket or spawns a
//! process. The fixture run is 200 cloud + 200 local messages whose
//! latencies rise linearly with the index, so every nearest-rank figure is
//! known in closed form (worked out next to each assert).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]

use super::*;
use std::collections::BTreeSet;
use std::path::PathBuf;

use Outcome::{Busy, Error, Ok as Done, Skipped, Timeout};

// ---------- fixtures ----------

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

fn digest(c: char) -> String {
    format!("sha256:{}", c.to_string().repeat(64))
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

/// Fixed non-AI hops (ms): t0->t1, t1->t2, t2->t3, then t4->t5, t5->t6;
/// the t6->t7 hop is a parameter. Sum of the fixed five = 380.
const H1: u64 = 50;
const H2: u64 = 100;
const H3: u64 = 60;
const H5: u64 = 150;
const H6: u64 = 20;
const H7: u64 = 600;
/// t0 -> t3.
const PRE: u64 = H1 + H2 + H3; // 210

type Rel<'a> = (&'a str, Outcome, u64, u64);

/// A sample whose attempts are given relative to t3. The AI hop is the end
/// of the last attempt; the t6->t7 hop is `h7`.
fn mk_h7(id: &str, t0: u64, rel: &[Rel<'_>], h7: u64) -> Sample {
    let ai = rel.last().map(|a| a.3).unwrap_or(0);
    let hops = [H1, H2, H3, ai, H5, H6, h7];
    let mut t = [t0; 8];
    for k in 1..8 {
        t[k] = t[k - 1] + hops[k - 1];
    }
    let t3 = t[3];
    let attempts = rel
        .iter()
        .map(|&(p, o, s, e)| Attempt {
            provider: p.to_string(),
            outcome: o,
            start_ms: t3 + s,
            end_ms: t3 + e,
        })
        .collect();
    Sample {
        msg_id: id.to_string(),
        t,
        attempts,
    }
}

fn mk(id: &str, t0: u64, rel: &[Rel<'_>]) -> Sample {
    mk_h7(id, t0, rel, H7)
}

/// Default-chain attempts for a cloud reply after `d` ms of AI hop:
/// codex answers within its 3.0 s cap; else claude within the 1.45 s it
/// gets after a full step 1; else openai with the rest.
fn cloud_attempts(d: u64) -> Vec<Rel<'static>> {
    if d <= 3_000 {
        vec![("codex_cli", Done, 0, d)]
    } else if d <= 4_450 {
        vec![("codex_cli", Timeout, 0, 3_000), ("claude_cli", Done, 3_000, d)]
    } else {
        vec![
            ("codex_cli", Timeout, 0, 3_000),
            ("claude_cli", Timeout, 3_000, 4_450),
            ("openai_api", Done, 4_450, d),
        ]
    }
}

/// Cloud steps exhausted at exactly the window end, then Qwen for `q` ms.
fn local_attempts(q: u64, qwen: Outcome) -> Vec<Rel<'static>> {
    vec![
        ("codex_cli", Timeout, 0, 3_000),
        ("claude_cli", Timeout, 3_000, 4_450),
        ("openai_api", Error, 4_450, 5_450),
        ("qwen_local", qwen, 5_450, 5_450 + q),
    ]
}

/// Cloud message i (0..200): AI hop 1000 + 20i, latency 1980 + 20i.
/// Pairs share t0 so exactly two cloud permits are in use.
fn cloud(i: u64) -> Sample {
    mk(&format!("c{i:03}"), (i / 2) * 6_000, &cloud_attempts(1_000 + 20 * i))
}

const LOCAL_BASE: u64 = 600_000;

fn local_t0(j: u64) -> u64 {
    LOCAL_BASE + j * 10_000
}

/// Local message j (0..200): Qwen 4000 + 30j, latency 10430 + 30j.
/// 10 s apart, so the single local permit is never shared.
fn local(j: u64) -> Sample {
    mk(&format!("l{j:03}"), local_t0(j), &local_attempts(4_000 + 30 * j, Done))
}

/// Exhausted chain (group asked): latency 210 + 17450 + 770 = 18430.
fn asked(k: u64, t0: u64) -> Sample {
    mk(&format!("a{k:03}"), t0, &local_attempts(12_000, Timeout))
}

fn asked_with_latency(id: &str, t0: u64, latency: u64) -> Sample {
    mk_h7(id, t0, &local_attempts(12_000, Timeout), H7 + latency - 18_430)
}

fn chain() -> Vec<ChainStep> {
    DEFAULT_CHAIN.to_vec()
}

fn green() -> RunInput {
    let mut samples: Vec<Sample> = (0..200).map(cloud).collect();
    samples.extend((0..200).map(local));
    RunInput {
        chain: chain(),
        samples,
    }
}

/// Last t7 of the green run: local 199 = 600000 + 1990000 + 16400.
const GREEN_WALL: u64 = 2_606_400;

fn replace(mut input: RunInput, s: Sample) -> RunInput {
    let slot = input
        .samples
        .iter_mut()
        .find(|x| x.msg_id == s.msg_id)
        .unwrap_or_else(|| panic!("no sample {}", s.msg_id));
    *slot = s;
    input
}

fn has(r: &Report, v: &Violation) -> bool {
    r.violations.contains(v)
}

fn ids(prefix: &str) -> impl Fn(u64) -> String + '_ {
    move |i| format!("{prefix}{i:03}")
}

const GREEN_CLOUD: PathStats = PathStats {
    n: 200,
    p50_ms: 3_960,  // rank 100 -> i = 99: 1980 + 1980
    p95_ms: 5_760,  // rank 190 -> i = 189: 1980 + 3780
    max_ms: 5_960,  // i = 199
    hop_p95_ms: [H1, H2, H3, 4_780, H5, H6, H7], // AI 1000 + 20*189
};

const GREEN_LOCAL: PathStats = PathStats {
    n: 200,
    p50_ms: 13_400, // j = 99: 10430 + 2970
    p95_ms: 16_100, // j = 189: 10430 + 5670
    max_ms: 16_400, // j = 199
    hop_p95_ms: [H1, H2, H3, 15_120, H5, H6, H7], // 5450 + 4000 + 30*189
};

/// The JSON shape every rendered or committed `summary.json` must have.
fn assert_summary_shape(v: &serde_json::Value) {
    let obj = v.as_object().expect("summary.json is an object");
    let keys: BTreeSet<&str> = obj.keys().map(String::as_str).collect();
    let want: BTreeSet<&str> = ["unit", "commit", "image_digests", "pass", "numbers"]
        .into_iter()
        .collect();
    assert_eq!(keys, want, "summary.json top-level keys");
    assert_eq!(v["unit"], UNIT);
    assert!(v["commit"].is_string());
    assert!(v["image_digests"].is_array());
    assert!(v["pass"].is_boolean());
    let nums = v["numbers"].as_object().expect("numbers is an object");
    let got: BTreeSet<&str> = nums.keys().map(String::as_str).collect();
    let want: BTreeSet<&str> = NUMBER_KEYS.into_iter().collect();
    assert_eq!(got, want, "numbers{{}} keys");
    for (k, val) in nums {
        assert!(val.is_u64(), "numbers.{k} = {val} is a non-negative integer");
    }
}

fn num(v: &serde_json::Value, k: &str) -> u64 {
    v["numbers"][k]
        .as_u64()
        .unwrap_or_else(|| panic!("numbers.{k}"))
}

fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

// ---------- acceptance ids ----------

/// AT-NFR-1-a: n >= 200 per path, cloud p95 <= 8 s, local p95 <= window +
/// 12 s, every reply < 60 s, inside the permits and the 1 h wall cap.
/// The green sample run passes with exact nearest-rank figures.
#[test]
fn at_nfr_1_a() {
    assert_eq!(HOP_BUDGET_MS.iter().sum::<u64>(), CLOUD_P95_MS, "hop sum 8,000 ms");
    assert_eq!(CLOUD_P95_MS, 8_000);
    assert_eq!(LOCAL_P95_MS, 20_000, "8 s window + 12 s Qwen (NFR-1, FR-120)");
    assert_eq!(MAX_REPLY_MS, 60_000);
    assert_eq!(MIN_N, 200);
    assert_eq!((CLOUD_PERMITS, LOCAL_PERMITS), (2, 1));
    assert_eq!(WALL_CAP_MS, 3_600_000);

    let r = evaluate(&green());
    assert_eq!(r.violations, vec![], "green run has no violation");
    assert!(r.pass);
    assert_eq!(r.cloud, GREEN_CLOUD);
    assert_eq!(r.local, GREEN_LOCAL);
    assert_eq!(r.asked, 0);
    assert_eq!(r.wall_ms, GREEN_WALL);
    assert_eq!(r.max_cloud_permits, 2, "pairs share t0");
    assert_eq!(r.max_local_permits, 1);
}

/// AT-FR-13-a: calls follow the chain in Settings order. The default order
/// is pinned; a swapped Settings order is followed; attempts against the
/// configured order, repeats and unknown providers are caught.
#[test]
fn at_fr_13_a() {
    let names: Vec<&str> = DEFAULT_CHAIN.iter().map(|s| s.provider).collect();
    assert_eq!(names, ["codex_cli", "claude_cli", "openai_api", "qwen_local"]);
    let locals: Vec<bool> = DEFAULT_CHAIN.iter().map(|s| s.local).collect();
    assert_eq!(locals, [false, false, false, true]);
    let caps: Vec<Option<u64>> = DEFAULT_CHAIN.iter().map(|s| s.cap_ms).collect();
    assert_eq!(caps, [Some(3_000), Some(1_500), None, Some(12_000)]);

    // Settings swap: openai_api first. Samples that follow the new order
    // pass with the same timings as the green run.
    let swapped = vec![
        DEFAULT_CHAIN[2].clone(),
        DEFAULT_CHAIN[0].clone(),
        DEFAULT_CHAIN[1].clone(),
        DEFAULT_CHAIN[3].clone(),
    ];
    let mut samples: Vec<Sample> = (0..200u64)
        .map(|i| mk(&ids("c")(i), (i / 2) * 6_000, &[("openai_api", Done, 0, 1_000 + 20 * i)]))
        .collect();
    samples.extend((0..200u64).map(|j| {
        let q = 4_000 + 30 * j;
        mk(
            &ids("l")(j),
            local_t0(j),
            &[
                ("openai_api", Error, 0, 1_000),
                ("codex_cli", Timeout, 1_000, 4_000),
                ("claude_cli", Timeout, 4_000, 5_450),
                ("qwen_local", Done, 5_450, 5_450 + q),
            ],
        )
    }));
    let r = evaluate(&RunInput {
        chain: swapped.clone(),
        samples,
    });
    assert_eq!(r.violations, vec![], "new Settings order followed");
    assert_eq!(r.cloud, GREEN_CLOUD);
    assert_eq!(r.local, GREEN_LOCAL);

    // The old order under the swapped chain: openai after codex/claude.
    let r = evaluate(&RunInput {
        chain: swapped,
        samples: green().samples,
    });
    assert!(!r.pass);
    let order = |id: &str| Violation::ChainOrder { msg_id: id.into() };
    assert!(has(&r, &order("l000")) && has(&r, &order("l199")));
    assert!(has(&r, &order("c173")), "c173: codex, claude, openai");
    assert!(!has(&r, &order("c000")), "c000: codex alone is in order");
    assert!(!has(&r, &order("c172")), "c172: codex, claude is in order");

    // Default chain: reversed steps and a repeated step break the order.
    let rev = mk("c010", 30_000, &[("claude_cli", Timeout, 0, 1_000), ("codex_cli", Done, 1_000, 1_200)]);
    let rep = mk("c020", 60_000, &[("codex_cli", Timeout, 0, 1_000), ("codex_cli", Done, 1_000, 1_200)]);
    let r = evaluate(&replace(replace(green(), rev), rep));
    assert!(has(&r, &order("c010")), "claude before codex");
    assert!(has(&r, &order("c020")), "codex twice");
    assert!(!r.pass);

    // A provider that is not in the chain.
    let odd = mk("c030", 90_000, &[("gemini_api", Done, 0, 1_600)]);
    let r = evaluate(&replace(green(), odd));
    assert!(has(
        &r,
        &Violation::UnknownProvider {
            msg_id: "c030".into(),
            provider: "gemini_api".into()
        }
    ));
    assert!(!r.pass);
}

/// AT-FR-120-a: fall through inside one shared 5.45 s cloud window with
/// sub-caps (step 1 <= 3.0 s, step 2 <= 1.5 s and never into the 1.0 s the
/// rest step keeps), then Qwen for at most 12 s. Exact boundaries pass.
#[test]
fn at_fr_120_a() {
    let cap = |id: &str, p: &str| Violation::StepCap {
        msg_id: id.into(),
        provider: p.into(),
    };

    // Boundaries: openai ends exactly at the window end; Qwen exactly 12 s;
    // step 1 error at 3 s then step 2 answers in the 1.45 s it has left.
    let edge_cloud = mk(
        "c199",
        99 * 6_000,
        &[
            ("codex_cli", Error, 0, 3_000),
            ("claude_cli", Timeout, 3_000, 4_450),
            ("openai_api", Done, 4_450, 5_450),
        ],
    );
    let edge_local = mk("l199", local_t0(199), &local_attempts(12_000, Done));
    let edge_s2 = mk("c198", 99 * 6_000, &[("codex_cli", Error, 0, 3_000), ("claude_cli", Done, 3_000, 4_450)]);
    let r = evaluate(&replace(replace(replace(green(), edge_cloud), edge_local), edge_s2));
    assert_eq!(r.violations, vec![], "boundaries are inclusive");
    assert_eq!(r.cloud.max_ms, PRE + 5_450 + 770); // 6430
    assert_eq!(r.local.max_ms, PRE + 5_450 + 12_000 + 770); // 18430

    // Step 1 over its 3.0 s cap.
    let s = mk("c100", 50 * 6_000, &[("codex_cli", Timeout, 0, 3_001), ("claude_cli", Done, 3_001, 4_000)]);
    let r = evaluate(&replace(green(), s));
    assert!(has(&r, &cap("c100", "codex_cli")));
    assert!(!r.pass);

    // Step 2 over its 1.5 s cap.
    let s = mk("c101", 50 * 6_000, &[("claude_cli", Done, 0, 1_501)]);
    let r = evaluate(&replace(green(), s));
    assert!(has(&r, &cap("c101", "claude_cli")));

    // Step 2 runs its full 1.5 s after a full step 1: it ate into the 1.0 s
    // the rest step keeps (t3 + 4450 is the latest it may end).
    let s = mk(
        "c102",
        51 * 6_000,
        &[
            ("codex_cli", Timeout, 0, 3_000),
            ("claude_cli", Timeout, 3_000, 4_500),
            ("openai_api", Done, 4_500, 5_000),
        ],
    );
    let r = evaluate(&replace(green(), s));
    assert!(has(&r, &cap("c102", "claude_cli")));
    assert!(!has(&r, &cap("c102", "codex_cli")));

    // The rest step runs 1 ms past the shared window.
    let s = mk(
        "c103",
        51 * 6_000,
        &[
            ("codex_cli", Timeout, 0, 3_000),
            ("claude_cli", Timeout, 3_000, 4_450),
            ("openai_api", Done, 4_450, 5_451),
        ],
    );
    let r = evaluate(&replace(green(), s));
    assert!(has(&r, &Violation::CloudWindow { msg_id: "c103".into() }));
    assert!(!has(&r, &cap("c103", "openai_api")), "the rest step has no own cap");

    // A local message whose cloud phase overran the window before Qwen.
    let s = mk(
        "l050",
        local_t0(50),
        &[
            ("codex_cli", Timeout, 0, 3_000),
            ("claude_cli", Timeout, 3_000, 4_450),
            ("openai_api", Error, 4_450, 5_500),
            ("qwen_local", Done, 5_500, 9_000),
        ],
    );
    let r = evaluate(&replace(green(), s));
    assert!(has(&r, &Violation::CloudWindow { msg_id: "l050".into() }));

    // Qwen 1 ms over its 12 s step: should have fallen through to the group.
    let s = mk("l100", local_t0(100), &local_attempts(12_001, Done));
    let r = evaluate(&replace(green(), s));
    assert!(has(&r, &cap("l100", "qwen_local")));
    assert!(!r.pass);
}

/// summary.json for U3.02b is committed with linux.log and windows.log,
/// complete, green and inside every gate (03-w3 §1.3). Stays red until the
/// real n >= 200 run on the PC stack commits `evidence/U3.02b/`.
#[test]
#[ignore = "needs U3.02b PC-stack evidence after U2.00"]
#[allow(non_snake_case)]
fn U3_02b_evidence_summary_json_complete() {
    let dir = repo_root().join("evidence").join("U3.02b");
    for f in ["linux.log", "windows.log", "summary.json"] {
        let len = std::fs::metadata(dir.join(f))
            .unwrap_or_else(|e| panic!("evidence/U3.02b/{f}: {e}"))
            .len();
        assert!(len > 0, "evidence/U3.02b/{f} is empty");
    }
    let text = std::fs::read_to_string(dir.join("summary.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).expect("summary.json is valid JSON");
    assert_summary_shape(&v);

    let commit = v["commit"].as_str().unwrap();
    assert!(is_hex(commit, 40), "commit {commit:?} is 40 lowercase hex");
    let digests = v["image_digests"].as_array().unwrap();
    assert!(!digests.is_empty(), "image digests published (NFR-20)");
    for d in digests {
        let d = d.as_str().expect("digest is a string");
        let hex = d.strip_prefix("sha256:").unwrap_or("");
        assert!(is_hex(hex, 64), "digest {d:?}");
    }
    assert_eq!(v["pass"], true, "AI latency run green");
    assert_eq!(num(&v, "violations"), 0);
    assert!(num(&v, "cloud_n") >= MIN_N, "cloud n >= 200");
    assert!(num(&v, "local_n") >= MIN_N, "local n >= 200");
    for p in ["cloud", "local"] {
        let (p50, p95, max) = (
            num(&v, &format!("{p}_p50_ms")),
            num(&v, &format!("{p}_p95_ms")),
            num(&v, &format!("{p}_max_ms")),
        );
        assert!(p50 <= p95 && p95 <= max, "{p}: {p50} <= {p95} <= {max}");
        assert!(max < MAX_REPLY_MS, "{p} max {max} < 60 s");
    }
    assert!(num(&v, "cloud_p95_ms") <= CLOUD_P95_MS);
    assert!(num(&v, "local_p95_ms") <= LOCAL_P95_MS);
    assert!(num(&v, "max_cloud_permits") <= u64::from(CLOUD_PERMITS));
    assert!(num(&v, "max_local_permits") <= u64::from(LOCAL_PERMITS));
    let wall = num(&v, "wall_ms");
    assert!(wall > 0 && wall <= WALL_CAP_MS, "wall {wall} ms within 1 h");
}

// ---------- suite rules ----------

/// Cloud p95 gate is inclusive: 8000 passes, 8001 fails.
#[test]
fn cloud_p95_gate_is_inclusive_at_8000_ms() {
    let run = |p95: u64| {
        let mut input = green();
        for i in 0..200u64 {
            let latency = match i {
                0..=188 => 3_000,
                189 => p95,
                _ => 9_000,
            };
            // AI hop 1000, so t6->t7 = latency - 1380.
            let s = mk_h7(&ids("c")(i), (i / 2) * 6_000, &[("codex_cli", Done, 0, 1_000)], latency - 1_380);
            input = replace(input, s);
        }
        evaluate(&input)
    };
    let r = run(8_000);
    assert_eq!(r.cloud.p95_ms, 8_000);
    assert_eq!(r.cloud.max_ms, 9_000);
    assert_eq!(r.violations, vec![]);
    let r = run(8_001);
    assert_eq!(
        r.violations,
        vec![Violation::P95OverGate {
            path: Path::Cloud,
            p95_ms: 8_001
        }]
    );
    assert!(!r.pass);
}

/// Local p95 gate is inclusive: 20000 passes, 20001 fails.
#[test]
fn local_p95_gate_is_inclusive_at_20000_ms() {
    let run = |p95: u64| {
        let mut input = green();
        for j in 0..200u64 {
            let latency = match j {
                0..=188 => 12_000,
                189 => p95,
                _ => 21_000,
            };
            // Qwen 4000: t0->t6 = 210 + 9450 + 170 = 9830.
            let s = mk_h7(&ids("l")(j), local_t0(j), &local_attempts(4_000, Done), latency - 9_830);
            input = replace(input, s);
        }
        evaluate(&input)
    };
    let r = run(20_000);
    assert_eq!(r.local.p95_ms, 20_000);
    assert_eq!(r.local.p50_ms, 12_000);
    assert_eq!(r.violations, vec![]);
    let r = run(20_001);
    assert_eq!(
        r.violations,
        vec![Violation::P95OverGate {
            path: Path::Local,
            p95_ms: 20_001
        }]
    );
}

/// n >= 200 on each path independently; asked messages never count toward
/// either path; nearest rank uses ceil; an empty path reports zeros.
#[test]
fn each_path_needs_200_samples_and_asked_do_not_count() {
    // Drop c000; add five asked messages after the local block.
    let mut input = green();
    input.samples.retain(|s| s.msg_id != "c000");
    for k in 0..5 {
        input.samples.push(asked(k, 2_700_000 + k * 20_000));
    }
    let r = evaluate(&input);
    assert_eq!(r.asked, 5);
    assert_eq!(r.cloud.n, 199);
    // n = 199: p95 rank ceil(189.05) = 190 -> c190 = 1980 + 3800;
    // p50 rank ceil(99.5) = 100 -> c100 = 1980 + 2000.
    assert_eq!(r.cloud.p95_ms, 5_780);
    assert_eq!(r.cloud.p50_ms, 3_980);
    assert_eq!(
        r.violations,
        vec![Violation::TooFewSamples {
            path: Path::Cloud,
            n: 199
        }]
    );
    assert!(!r.pass);

    let mut input = green();
    input.samples.retain(|s| s.msg_id != "l123");
    let r = evaluate(&input);
    assert_eq!(
        r.violations,
        vec![Violation::TooFewSamples {
            path: Path::Local,
            n: 199
        }]
    );

    // No cloud samples at all.
    let mut input = green();
    input.samples.retain(|s| s.msg_id.starts_with('l'));
    let r = evaluate(&input);
    assert_eq!(r.cloud, PathStats::default());
    assert_eq!(r.local, GREEN_LOCAL);
    assert_eq!(
        r.violations,
        vec![Violation::TooFewSamples {
            path: Path::Cloud,
            n: 0
        }]
    );
}

/// Asked messages are reported, leave both paths unchanged, and still
/// count toward the wall time and the permits.
#[test]
fn asked_messages_are_counted_apart() {
    let mut input = green();
    for k in 0..3 {
        input.samples.push(asked(k, 2_700_000 + k * 20_000));
    }
    let r = evaluate(&input);
    assert_eq!(r.violations, vec![]);
    assert_eq!(r.asked, 3);
    assert_eq!(r.cloud, GREEN_CLOUD);
    assert_eq!(r.local, GREEN_LOCAL);
    assert_eq!(r.wall_ms, 2_740_000 + 18_430);

    // Two asked messages whose Qwen steps overlap break the local permit.
    let mut input = green();
    input.samples.push(asked(0, 2_700_000));
    input.samples.push(asked(1, 2_705_000));
    let r = evaluate(&input);
    assert_eq!(r.max_local_permits, 2);
    assert!(has(&r, &Violation::LocalPermits { max: 2 }));
}

/// Every reply, asked ones included, must be strictly under 60 s.
#[test]
fn max_reply_is_strictly_under_60_s() {
    let mut ok = green();
    ok.samples.push(asked_with_latency("a000", 2_700_000, 59_999));
    let r = evaluate(&ok);
    assert_eq!(r.violations, vec![]);

    let mut bad = green();
    bad.samples.push(asked_with_latency("a000", 2_700_000, 60_000));
    let r = evaluate(&bad);
    assert_eq!(
        r.violations,
        vec![Violation::OverMaxReply {
            msg_id: "a000".into(),
            ms: 60_000
        }]
    );

    // A cloud reply at 60 s fails even though p95 is unaffected, and it
    // stays in the statistics (cloud max).
    let s = mk_h7("c199", 99 * 6_000, &cloud_attempts(4_980), H7 + 60_000 - 5_960);
    let r = evaluate(&replace(green(), s));
    assert_eq!(r.cloud.max_ms, 60_000);
    assert_eq!(r.cloud.p95_ms, GREEN_CLOUD.p95_ms);
    assert!(has(
        &r,
        &Violation::OverMaxReply {
            msg_id: "c199".into(),
            ms: 60_000
        }
    ));
    assert!(!r.pass);
}

/// Malformed samples are reported and left out of the statistics, the wall
/// time and the permit count. They sit past the wall cap and on top of
/// busy permits, so including any of them would show.
#[test]
fn malformed_samples_are_reported_and_excluded() {
    let far = 3_700_000;
    let mut input = green();

    let mut back = mk("x-mono", far, &cloud_attempts(1_000));
    back.t[5] = back.t[4] - 1;
    input.samples.push(back);

    // Duplicate of c000 at the same time: a third cloud permit if counted.
    input.samples.push(cloud(0));

    let mut empty = mk("x-empty", far, &[("codex_cli", Done, 0, 1_000)]);
    empty.attempts.clear();
    input.samples.push(empty);

    input.samples.push(mk(
        "x-ok-first",
        far,
        &[("codex_cli", Done, 0, 1_000), ("claude_cli", Error, 1_000, 1_200)],
    ));
    input.samples.push(mk(
        "x-two-ok",
        far,
        &[("codex_cli", Done, 0, 1_000), ("claude_cli", Done, 1_000, 1_200)],
    ));
    input.samples.push(mk(
        "x-overlap",
        far,
        &[("codex_cli", Timeout, 0, 1_000), ("claude_cli", Done, 900, 1_200)],
    ));
    let mut outside = mk("x-outside", far, &[("codex_cli", Done, 0, 1_000)]);
    outside.attempts[0].end_ms = outside.t[4] + 1;
    input.samples.push(outside);
    let mut inverted = mk("x-inverted", far, &[("codex_cli", Done, 0, 1_000)]);
    inverted.attempts[0].start_ms = inverted.t[3] + 600;
    inverted.attempts[0].end_ms = inverted.t[3] + 500;
    input.samples.push(inverted);
    input.samples.push(mk("x-unknown", far, &[("mystery", Done, 0, 1_000)]));

    let r = evaluate(&input);
    let v = |x: Violation| assert!(has(&r, &x), "missing {x:?} in {:?}", r.violations);
    v(Violation::NonMonotonic {
        msg_id: "x-mono".into(),
    });
    v(Violation::DuplicateMsg {
        msg_id: "c000".into(),
    });
    for id in ["x-empty", "x-ok-first", "x-two-ok", "x-overlap", "x-outside", "x-inverted"] {
        v(Violation::BadAttempts { msg_id: id.into() });
    }
    v(Violation::UnknownProvider {
        msg_id: "x-unknown".into(),
        provider: "mystery".into(),
    });
    assert!(!r.pass);
    assert_eq!(r.cloud, GREEN_CLOUD, "malformed samples left out");
    assert_eq!(r.local, GREEN_LOCAL);
    assert_eq!(r.asked, 0);
    assert_eq!(r.wall_ms, GREEN_WALL);
    assert_eq!(r.max_cloud_permits, 2);
    assert!(!r.violations.iter().any(|x| matches!(
        x,
        Violation::WallTime { .. } | Violation::CloudPermits { .. } | Violation::TooFewSamples { .. }
    )));
}

/// Cloud permits: peak 2, half-open intervals, local messages' cloud steps
/// count, Skipped/Busy hold nothing. Local permit: peak 1.
#[test]
fn permits_cloud_two_local_one() {
    // c000 holds [210, 1210), c001 [210, 1230). c002 starting at 1210
    // touches c000's end: still 2. Starting at 1209: 3.
    let at = |t0: u64| mk("c002", t0, &cloud_attempts(1_040));
    let r = evaluate(&replace(green(), at(1_000)));
    assert_eq!(r.violations, vec![], "touching intervals do not overlap");
    assert_eq!(r.max_cloud_permits, 2);
    let r = evaluate(&replace(green(), at(999)));
    assert_eq!(r.max_cloud_permits, 3);
    assert_eq!(r.violations, vec![Violation::CloudPermits { max: 3 }]);

    // Busy and Skipped attempts during the pair's calls hold no permit.
    let s = mk(
        "c002",
        0,
        &[
            ("codex_cli", Skipped, 0, 0),
            ("claude_cli", Busy, 0, 1_100),
            ("openai_api", Done, 1_100, 1_500),
        ],
    );
    let r = evaluate(&replace(green(), s));
    assert_eq!(r.violations, vec![]);
    assert_eq!(r.max_cloud_permits, 2);

    // A local message's cloud steps hold cloud permits: l000 moved onto
    // the c000/c001 pair.
    let s = mk("l000", 0, &local_attempts(4_000, Done));
    let r = evaluate(&replace(green(), s));
    assert!(has(&r, &Violation::CloudPermits { max: 3 }));

    // Two Qwen calls at once.
    let s = mk("l001", local_t0(0) + 3_000, &local_attempts(4_030, Done));
    let r = evaluate(&replace(green(), s));
    assert_eq!(r.max_local_permits, 2);
    assert_eq!(r.violations, vec![Violation::LocalPermits { max: 2 }]);
}

/// Run wall time (min t0 to max t7) is capped at 1 h, inclusive.
#[test]
fn wall_time_cap_is_one_hour() {
    let mut ok = green();
    ok.samples.push(asked(0, WALL_CAP_MS - 18_430));
    let r = evaluate(&ok);
    assert_eq!(r.wall_ms, WALL_CAP_MS);
    assert_eq!(r.violations, vec![]);

    let mut bad = green();
    bad.samples.push(asked(0, WALL_CAP_MS - 18_430 + 1));
    let r = evaluate(&bad);
    assert_eq!(r.violations, vec![Violation::WallTime { ms: WALL_CAP_MS + 1 }]);
    assert!(!r.pass);
}

/// Input order does not change the report; violations are sorted and
/// listed once each.
#[test]
fn report_is_order_independent_sorted_and_deduplicated() {
    let mut input = replace(green(), mk("c050", 25 * 6_000, &[("codex_cli", Done, 0, 3_100)]));
    input = replace(input, mk("l007", local_t0(7), &local_attempts(12_500, Done)));
    input.samples.push(cloud(5));
    input.samples.push(cloud(5));
    let a = evaluate(&input);
    let mut rev = input.clone();
    rev.samples.reverse();
    let b = evaluate(&rev);
    let mut rot = input.clone();
    rot.samples.rotate_left(137);
    let c = evaluate(&rot);
    assert_eq!(a, b);
    assert_eq!(a, c);
    let mut sorted = a.violations.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(a.violations, sorted, "sorted, no repeats");
    assert_eq!(
        a.violations
            .iter()
            .filter(|v| **v == Violation::DuplicateMsg { msg_id: "c005".into() })
            .count(),
        1
    );
}

/// summary.json renders the report exactly and refuses bad commit/digests.
#[test]
fn summary_json_renders_report_and_refuses_bad_ids() {
    let r = evaluate(&green());
    let text = r.summary_json(COMMIT, &[digest('a'), digest('b')]).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_summary_shape(&v);
    assert_eq!(v["commit"], COMMIT);
    assert_eq!(v["image_digests"], serde_json::json!([digest('a'), digest('b')]));
    assert_eq!(v["pass"], true);
    let want = [
        ("cloud_n", 200),
        ("cloud_p50_ms", 3_960),
        ("cloud_p95_ms", 5_760),
        ("cloud_max_ms", 5_960),
        ("local_n", 200),
        ("local_p50_ms", 13_400),
        ("local_p95_ms", 16_100),
        ("local_max_ms", 16_400),
        ("asked", 0),
        ("wall_ms", GREEN_WALL),
        ("max_cloud_permits", 2),
        ("max_local_permits", 1),
        ("violations", 0),
    ];
    for (k, n) in want {
        assert_eq!(num(&v, k), n, "numbers.{k}");
    }

    // A failing run renders pass=false and its violation count.
    let mut input = green();
    input.samples.retain(|s| s.msg_id != "c000" && s.msg_id != "l000");
    let bad = evaluate(&input);
    let v: serde_json::Value = serde_json::from_str(&bad.summary_json(COMMIT, &[digest('c')]).unwrap()).unwrap();
    assert_eq!(v["pass"], false);
    assert_eq!(num(&v, "violations"), 2);
    assert_eq!(num(&v, "cloud_n"), 199);

    let err = |c: &str, d: &[String]| r.summary_json(c, d).unwrap_err();
    assert_eq!(err(&COMMIT.to_uppercase(), &[digest('a')]), SummaryError::BadCommit);
    assert_eq!(err(&COMMIT[..39], &[digest('a')]), SummaryError::BadCommit);
    assert_eq!(err(&format!("{COMMIT}0"), &[digest('a')]), SummaryError::BadCommit);
    assert_eq!(err(COMMIT, &[]), SummaryError::NoDigests);
    let short = format!("sha256:{}", "a".repeat(63));
    assert_eq!(err(COMMIT, &[digest('a'), short.clone()]), SummaryError::BadDigest(short));
    let algo = format!("sha512:{}", "a".repeat(64));
    assert_eq!(
        err(COMMIT, std::slice::from_ref(&algo)),
        SummaryError::BadDigest(algo)
    );
}

/// The suite never reaches a real model: no socket, process or HTTP client
/// in any non-test file of this directory (ruling on issue #167).
#[test]
fn suite_makes_no_network_or_process_calls() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("latency").join("ai");
    let banned = [
        "TcpStream",
        "UdpSocket",
        "TcpListener",
        "std::net",
        "std::process",
        "Command::new",
        "reqwest",
        "hyper",
        "ureq",
        "tokio",
    ];
    let mut checked = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if !name.ends_with(".rs") || name == "tests.rs" {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        for b in banned {
            assert!(!text.contains(b), "{name} mentions {b}");
        }
        checked += 1;
    }
    assert!(checked >= 1, "mod.rs scanned");
}
