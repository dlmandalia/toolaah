//! U3.01 holdout tests (red first). Each `at_fr_*` test proves the report
//! turns the golden case(s) behind one acceptance id into PASS on a clean
//! run and FAIL on the deviation that FR forbids. Case data is synthetic:
//! the report compares expected vs actual, it does not interpret writes.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]

use super::json_check::{self, Json};
use super::*;
use std::collections::BTreeSet;
use std::path::PathBuf;

// ---------- fixtures ----------

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

fn digest(c: char) -> String {
    format!("sha256:{}", c.to_string().repeat(64))
}

fn s(v: &str) -> String {
    v.to_string()
}

/// Expected outcome per golden case (07-test-plan §3, abridged into
/// canonical write descriptors).
fn expected_for(id: &str) -> Expected {
    let w = |v: &[&str]| v.iter().map(|x| s(x)).collect::<Vec<_>>();
    match id {
        "GC-01a" => Expected {
            writes: w(&["trade side=sell qty_kg=60 prem=-1100 mcx=null party=Chintamani status=UNPRICED"]),
            asks: 0,
            reply_contains: None,
            eyes: true,
        },
        "GC-01b" => Expected {
            writes: w(&["trade qty_kg=30 mcx=167769 prem=-400 net=167369 party=Shyam"]),
            asks: 0,
            reply_contains: None,
            eyes: true,
        },
        "GC-01c" => Expected {
            writes: w(&["trade qty_kg=120 mcx=151982 prem=-50 net=151932 party=Moon_Star"]),
            asks: 0,
            reply_contains: None,
            eyes: true,
        },
        "GC-01d" => Expected {
            writes: w(&["trade qty_kg=60 gst_incl=180300 prem=null mcx=null party=Parekh"]),
            asks: 0,
            reply_contains: None,
            eyes: true,
        },
        "GC-01e" | "GC-01h" | "GC-04b" => Expected {
            writes: vec![],
            asks: 1,
            reply_contains: None,
            eyes: false,
        },
        "GC-01f" => Expected {
            writes: w(&["pending_note stop_buy_limit=171100 qty_peti=4"]),
            asks: 0,
            reply_contains: None,
            eyes: false,
        },
        "GC-01g" => Expected::default(),
        "GC-01i" => Expected {
            writes: w(&["trade side=buy metal=gold qty_g=3000 party=AMS"]),
            asks: 0,
            reply_contains: None,
            eyes: true,
        },
        "GC-02" => Expected {
            writes: w(&["trade open=6 add_qty_peti=4", "trade new qty_peti=10"]),
            asks: 1,
            reply_contains: Some(s("already 6")),
            eyes: true,
        },
        "GC-03a" => Expected {
            writes: w(&["trade qty_kg=210 mcx=169536 party=Chintamani status=INCOMPLETE awaiting=premium"]),
            asks: 1,
            reply_contains: None,
            eyes: true,
        },
        "GC-03b" => Expected {
            writes: w(&["trade qty_kg=30 mcx=159320 prem=-300 net=159020 party=Jain_Jwels status=COMPLETE"]),
            asks: 0,
            reply_contains: None,
            eyes: true,
        },
        "GC-04a" => Expected {
            writes: w(&["alloc bar=004647 trade=oldest", "alloc bar=004645 trade=newer"]),
            asks: 0,
            reply_contains: None,
            eyes: true,
        },
        other => panic!("no fixture for {other}"),
    }
}

/// The actual outcome a correct system records for `e`.
fn mirror(e: &Expected) -> Actual {
    Actual {
        writes: e.writes.clone(),
        asks: e.asks,
        replies: e
            .reply_contains
            .as_ref()
            .map(|r| vec![format!("noted: {r} booked")])
            .unwrap_or_default(),
        eyes: e.eyes,
    }
}

/// A fully green run: every case matches, overhead well inside budget, one
/// shadow diff explained by a logged ruling.
fn clean() -> RunInput {
    let cases = REQUIRED_CASES
        .iter()
        .map(|id| {
            let expected = expected_for(id);
            CaseResult {
                id: s(id),
                actual: mirror(&expected),
                expected,
                overhead_us: vec![900, 1_100],
            }
        })
        .collect();
    RunInput {
        commit: s(COMMIT),
        image_digests: vec![digest('a'), digest('b'), digest('c'), digest('d')],
        cases,
        shadow: vec![ShadowDiff {
            booking_id: s("B-0042"),
            field: s("rate"),
            db: s("159020"),
            sheet: s("159120"),
            reason: Some(s("ruling Lakshmana 21-11 rate fix")),
        }],
    }
}

fn case_mut<'a>(input: &'a mut RunInput, id: &str) -> &'a mut CaseResult {
    input.cases.iter_mut().find(|c| c.id == id).unwrap()
}

fn row<'a>(r: &'a Report, id: &str) -> &'a CaseRow {
    r.cases
        .iter()
        .find(|c| c.id == id)
        .unwrap_or_else(|| panic!("no case row {id}"))
}

fn at<'a>(r: &'a Report, at_id: &str) -> &'a AtRow {
    r.at_rows
        .iter()
        .find(|a| a.at_id == at_id)
        .unwrap_or_else(|| panic!("no AT row {at_id}"))
}

fn reasons_mention(row: &CaseRow, word: &str) -> bool {
    row.reasons
        .iter()
        .any(|r| r.to_ascii_lowercase().contains(word))
}

/// Clean run: the AT row passes with exactly the mapped FR and cases.
fn assert_at_clean(at_id: &str, fr: &str, cases: &[&str]) {
    let r = build(&clean());
    assert!(r.pass, "clean run must pass: {r:?}");
    let a = at(&r, at_id);
    assert_eq!(a.verdict, Verdict::Pass, "{at_id} on clean run");
    assert_eq!(a.fr, fr);
    assert_eq!(a.cases, cases.iter().map(|c| s(c)).collect::<Vec<_>>());
}

fn is_hex(v: &str, len: usize) -> bool {
    v.len() == len && v.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn valid_digest(v: &str) -> bool {
    v.strip_prefix("sha256:").is_some_and(|h| is_hex(h, 64))
}

const NUMBER_KEYS: [&str; 10] = [
    "cases_fail",
    "cases_missing",
    "cases_pass",
    "cases_total",
    "overhead_n",
    "overhead_p50_us",
    "overhead_p999_us",
    "overhead_p99_us",
    "shadow_diffs_total",
    "unexplained_shadow_diffs",
];

fn assert_summary_shape(v: &Json) {
    let top: BTreeSet<&str> = v.keys().into_iter().collect();
    assert_eq!(
        top,
        ["commit", "image_digests", "numbers", "pass", "unit"].into_iter().collect(),
        "summary.json top-level keys"
    );
    assert_eq!(v.get("unit").and_then(Json::as_str), Some(UNIT));
    assert!(v.get("pass").and_then(Json::as_bool).is_some(), "pass is a bool");
    assert!(v.get("commit").and_then(Json::as_str).is_some(), "commit is a string");
    let digests = v.get("image_digests").and_then(Json::as_arr).expect("image_digests array");
    assert!(digests.iter().all(|d| d.as_str().is_some()), "digests are strings");
    let numbers = v.get("numbers").expect("numbers");
    let keys: BTreeSet<&str> = numbers.keys().into_iter().collect();
    assert_eq!(keys, NUMBER_KEYS.into_iter().collect(), "numbers keys");
    for k in NUMBER_KEYS {
        assert!(numbers.get(k).and_then(Json::as_u64).is_some(), "numbers.{k} is an integer");
    }
}

fn num(v: &Json, key: &str) -> u64 {
    v.get("numbers").and_then(|n| n.get(key)).and_then(Json::as_u64).unwrap()
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

// ---------- acceptance ids ----------

/// FR-7: a trade with price but no premium is still recorded, INCOMPLETE in
/// pending (GC-03a). Not recording it must fail the AT.
#[test]
fn at_fr_7_a() {
    assert_at_clean("AT-FR-7-a", "FR-7", &["GC-03a"]);

    let mut input = clean();
    case_mut(&mut input, "GC-03a").actual.writes.clear();
    let r = build(&input);
    let c = row(&r, "GC-03a");
    assert_eq!(c.verdict, Verdict::Fail);
    assert!(reasons_mention(c, "write"), "reason names writes: {:?}", c.reasons);
    assert_eq!(at(&r, "AT-FR-7-a").verdict, Verdict::Fail);
    assert!(!r.pass);
}

/// FR-68: MCX without premium -> INCOMPLETE, no allotment, one ask. An
/// allotment row and a missing ask must fail; FR-69's case stays green.
#[test]
fn at_fr_68_a() {
    assert_at_clean("AT-FR-68-a", "FR-68", &["GC-03a"]);

    let mut input = clean();
    let c = case_mut(&mut input, "GC-03a");
    c.actual.writes.push(s("alloc bar=004647 trade=GC-03a"));
    c.actual.asks = 0;
    let r = build(&input);
    let c = row(&r, "GC-03a");
    assert_eq!(c.verdict, Verdict::Fail);
    assert!(reasons_mention(c, "write"), "reasons: {:?}", c.reasons);
    assert!(reasons_mention(c, "ask"), "reasons: {:?}", c.reasons);
    assert_eq!(at(&r, "AT-FR-68-a").verdict, Verdict::Fail);
    assert_eq!(at(&r, "AT-FR-69-a").verdict, Verdict::Pass);
    assert!(!r.pass);
}

/// FR-69: premium reply completes the trade with net = MCX + premium
/// (159320 - 300 = 159020, GC-03b). A wrong net must fail.
#[test]
fn at_fr_69_a() {
    assert_at_clean("AT-FR-69-a", "FR-69", &["GC-03b"]);

    let mut input = clean();
    case_mut(&mut input, "GC-03b").actual.writes =
        vec![s("trade qty_kg=30 mcx=159320 prem=-300 net=159620 party=Jain_Jwels status=COMPLETE")];
    let r = build(&input);
    assert_eq!(row(&r, "GC-03b").verdict, Verdict::Fail);
    assert_eq!(at(&r, "AT-FR-69-a").verdict, Verdict::Fail);
    assert_eq!(at(&r, "AT-FR-7-a").verdict, Verdict::Pass);
    assert_eq!(at(&r, "AT-FR-68-a").verdict, Verdict::Pass);
    assert!(!r.pass);
}

/// FR-70: "Total 10" with 6 booked adds only 4 (GC-02). Adding 10, or not
/// answering "already 6", must fail.
#[test]
fn at_fr_70_a() {
    assert_at_clean("AT-FR-70-a", "FR-70", &["GC-02"]);

    let mut input = clean();
    case_mut(&mut input, "GC-02").actual.writes =
        vec![s("trade open=6 add_qty_peti=10"), s("trade new qty_peti=10")];
    let r = build(&input);
    assert_eq!(row(&r, "GC-02").verdict, Verdict::Fail);
    assert_eq!(at(&r, "AT-FR-70-a").verdict, Verdict::Fail);
    assert_eq!(at(&r, "AT-FR-108-a").verdict, Verdict::Pass);

    let mut input = clean();
    case_mut(&mut input, "GC-02").actual.replies = vec![s("noted")];
    let r = build(&input);
    let c = row(&r, "GC-02");
    assert_eq!(c.verdict, Verdict::Fail);
    assert!(reasons_mention(c, "repl"), "reasons: {:?}", c.reasons);
    assert_eq!(at(&r, "AT-FR-70-a").verdict, Verdict::Fail);
}

/// FR-71: "10 more" records a new trade of 10 (GC-02). Dropping it fails.
#[test]
fn at_fr_71_a() {
    assert_at_clean("AT-FR-71-a", "FR-71", &["GC-02"]);

    let mut input = clean();
    case_mut(&mut input, "GC-02")
        .actual
        .writes
        .retain(|w| w != "trade new qty_peti=10");
    let r = build(&input);
    let c = row(&r, "GC-02");
    assert_eq!(c.verdict, Verdict::Fail);
    assert!(reasons_mention(c, "write"), "reasons: {:?}", c.reasons);
    assert_eq!(at(&r, "AT-FR-71-a").verdict, Verdict::Fail);
    assert_eq!(at(&r, "AT-FR-69-a").verdict, Verdict::Pass);
    assert!(!r.pass);
}

/// FR-108: an ambiguous number ('150169' GC-01e, bare '149450' GC-01h) ->
/// 0 writes, 1 group ask. Either case deviating fails the AT.
#[test]
fn at_fr_108_a() {
    assert_at_clean("AT-FR-108-a", "FR-108", &["GC-01e", "GC-01h"]);

    let mut input = clean();
    let c = case_mut(&mut input, "GC-01h");
    c.actual.writes = vec![s("trade mcx=149450")];
    c.actual.asks = 0;
    let r = build(&input);
    let c = row(&r, "GC-01h");
    assert_eq!(c.verdict, Verdict::Fail);
    assert!(reasons_mention(c, "write") && reasons_mention(c, "ask"), "reasons: {:?}", c.reasons);
    assert_eq!(row(&r, "GC-01e").verdict, Verdict::Pass);
    assert_eq!(at(&r, "AT-FR-108-a").verdict, Verdict::Fail);

    let mut input = clean();
    case_mut(&mut input, "GC-01e").actual.asks = 2;
    let r = build(&input);
    assert_eq!(row(&r, "GC-01e").verdict, Verdict::Fail);
    assert_eq!(at(&r, "AT-FR-108-a").verdict, Verdict::Fail);
    assert!(!r.pass);
}

/// FR-41: shadow run, 0 unexplained diffs (GC-10a). A diff with no reason,
/// or a blank reason, is unexplained and fails the AT and the run, while
/// the replayed cases stay green.
#[test]
fn at_fr_41_a() {
    assert_at_clean("AT-FR-41-a", "FR-41", &[SHADOW_CASE]);
    let r = build(&clean());
    assert_eq!((r.shadow_diffs_total, r.unexplained_shadow_diffs), (1, 0));

    let mut input = clean();
    let base = input.shadow[0].clone();
    input.shadow.push(ShadowDiff {
        booking_id: s("B-0043"),
        reason: None,
        ..base.clone()
    });
    input.shadow.push(ShadowDiff {
        booking_id: s("B-0044"),
        reason: Some(s("  \t")),
        ..base
    });
    let r = build(&input);
    assert_eq!((r.shadow_diffs_total, r.unexplained_shadow_diffs), (3, 2));
    assert_eq!(at(&r, "AT-FR-41-a").verdict, Verdict::Fail);
    assert!(r.cases.iter().all(|c| c.verdict == Verdict::Pass));
    assert!(!r.pass);
}

/// Acceptance evidence (03-w3 §1.3): the committed `evidence/U3.01/` holds
/// linux.log, windows.log, report.md and a complete, green summary.json.
#[test]
#[ignore = "needs U3.01 PC-stack evidence after U2.00"]
#[allow(non_snake_case)]
fn U3_01_evidence_summary_json_complete() {
    let dir = repo_root().join("evidence").join("U3.01");
    for f in ["linux.log", "windows.log", "report.md", "summary.json"] {
        let len = std::fs::metadata(dir.join(f))
            .unwrap_or_else(|e| panic!("evidence/U3.01/{f}: {e}"))
            .len();
        assert!(len > 0, "evidence/U3.01/{f} is empty");
    }
    let text = std::fs::read_to_string(dir.join("summary.json")).unwrap();
    let v = json_check::parse(&text).expect("summary.json is valid JSON");
    assert_summary_shape(&v);

    let commit = v.get("commit").and_then(Json::as_str).unwrap();
    assert!(is_hex(commit, 40), "commit {commit:?} is 40 lowercase hex");
    let digests = v.get("image_digests").and_then(Json::as_arr).unwrap();
    assert!(!digests.is_empty(), "image digests published (NFR-20)");
    for d in digests {
        assert!(valid_digest(d.as_str().unwrap()), "digest {d:?}");
    }
    assert_eq!(v.get("pass").and_then(Json::as_bool), Some(true), "golden run green");
    assert_eq!(num(&v, "cases_total"), REQUIRED_CASES.len() as u64);
    assert_eq!(num(&v, "cases_pass"), REQUIRED_CASES.len() as u64);
    assert_eq!(num(&v, "cases_fail"), 0);
    assert_eq!(num(&v, "cases_missing"), 0);
    assert_eq!(num(&v, "unexplained_shadow_diffs"), 0, "GC-10a gate");
    let n = num(&v, "overhead_n");
    assert!(n >= REQUIRED_CASES.len() as u64, "one overhead sample per replayed msg, got {n}");
    let (p50, p99, p999) = (
        num(&v, "overhead_p50_us"),
        num(&v, "overhead_p99_us"),
        num(&v, "overhead_p999_us"),
    );
    assert!(p50 <= p99 && p99 <= p999, "percentiles ordered: {p50} {p99} {p999}");
    assert!(p50 <= BUDGET_P50_US && p99 <= BUDGET_P99_US && p999 <= BUDGET_P999_US);
}

// ---------- report rules ----------

/// A missing case is MISSING, a duplicated case is FAIL; both fail the run
/// and the report still lists all 14 cases in order.
#[test]
fn report_missing_or_duplicate_case_fails() {
    let mut input = clean();
    input.cases.retain(|c| c.id != "GC-04b");
    let r = build(&input);
    let ids: Vec<&str> = r.cases.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, REQUIRED_CASES.to_vec());
    assert_eq!(row(&r, "GC-04b").verdict, Verdict::Missing);
    assert!(!r.pass);

    let mut input = clean();
    let dup = input.cases[0].clone();
    input.cases.push(dup);
    let r = build(&input);
    assert_eq!(r.cases.len(), REQUIRED_CASES.len());
    assert_eq!(row(&r, "GC-01a").verdict, Verdict::Fail);
    assert!(!r.pass);
}

/// No cases, no samples: every case MISSING, no replay AT passes, overhead
/// all zero, run fails.
#[test]
fn report_empty_run_fails() {
    let r = build(&RunInput {
        commit: s(COMMIT),
        image_digests: vec![digest('a')],
        ..RunInput::default()
    });
    assert_eq!(r.unit, UNIT);
    assert_eq!(r.cases.len(), REQUIRED_CASES.len());
    assert!(r.cases.iter().all(|c| c.verdict == Verdict::Missing));
    let at_ids: Vec<&str> = r.at_rows.iter().map(|a| a.at_id.as_str()).collect();
    assert_eq!(at_ids, AT_MAP.iter().map(|(a, _, _)| *a).collect::<Vec<_>>());
    for a in r.at_rows.iter().filter(|a| a.at_id != "AT-FR-41-a") {
        assert_ne!(a.verdict, Verdict::Pass, "{} with no cases", a.at_id);
    }
    assert_eq!(
        r.overhead,
        Overhead {
            n: 0,
            p50_us: 0,
            p99_us: 0,
            p999_us: 0
        }
    );
    assert!(!r.pass);
}

fn with_samples(samples: Vec<u64>) -> Report {
    let mut input = clean();
    for c in &mut input.cases {
        c.overhead_us.clear();
    }
    input.cases[0].overhead_us = samples;
    build(&input)
}

/// Nearest-rank percentiles over every message of every case; budget edges
/// are inclusive (5 / 20 / 50 ms).
#[test]
fn report_overhead_percentiles_and_budget_edges() {
    let r = build(&clean());
    assert_eq!(r.overhead.n, 2 * REQUIRED_CASES.len() as u64);

    let r = with_samples((1..=1000).collect());
    assert_eq!((r.overhead.n, r.overhead.p50_us, r.overhead.p99_us, r.overhead.p999_us), (1000, 500, 990, 999));
    assert!(r.pass);

    let r = with_samples(vec![7]);
    assert_eq!((r.overhead.p50_us, r.overhead.p99_us, r.overhead.p999_us), (7, 7, 7));

    let edge = |base: u64, hi: u64, k: usize| {
        let mut v = vec![base; 1000 - k];
        v.extend(std::iter::repeat_n(hi, k));
        with_samples(v)
    };
    // p50 edge: all samples at the budget.
    assert!(with_samples(vec![BUDGET_P50_US; 1000]).pass);
    assert!(!with_samples(vec![BUDGET_P50_US + 1; 1000]).pass);
    // p99 edge: the 990th value is the first of 11 high ones.
    let r = edge(1_000, BUDGET_P99_US, 11);
    assert_eq!(r.overhead.p99_us, BUDGET_P99_US);
    assert!(r.pass);
    assert!(!edge(1_000, BUDGET_P99_US + 1, 11).pass);
    // p99.9 edge: the 999th value is the first of 2 high ones.
    let r = edge(1_000, BUDGET_P999_US, 2);
    assert_eq!((r.overhead.p99_us, r.overhead.p999_us), (1_000, BUDGET_P999_US));
    assert!(r.pass);
    assert!(!edge(1_000, BUDGET_P999_US + 1, 2).pass);
    // No samples at all fails even when every case matches.
    assert!(!with_samples(vec![]).pass);
}

/// Writes compare as a multiset; eyes must match; `reply_contains = None`
/// means no reply at all; `Some` needs one reply containing the text.
#[test]
fn report_outcome_compare_rules() {
    let mut input = clean();
    case_mut(&mut input, "GC-02").actual.writes.reverse();
    case_mut(&mut input, "GC-04a").actual.writes.reverse();
    case_mut(&mut input, "GC-02").actual.replies =
        vec![s("hello"), s("you have already 6 peti open"), s("bye")];
    assert!(build(&input).pass, "order of writes and extra replies are fine");

    let mut input = clean();
    let c = case_mut(&mut input, "GC-01b");
    let w = c.actual.writes[0].clone();
    c.actual.writes.push(w);
    assert_eq!(row(&build(&input), "GC-01b").verdict, Verdict::Fail, "a duplicated write fails");

    let mut input = clean();
    case_mut(&mut input, "GC-01g").actual.eyes = true;
    let r = build(&input);
    let c = row(&r, "GC-01g");
    assert_eq!(c.verdict, Verdict::Fail);
    assert!(reasons_mention(c, "eyes"), "reasons: {:?}", c.reasons);

    let mut input = clean();
    case_mut(&mut input, "GC-01g").actual.replies = vec![s("ok")];
    let r = build(&input);
    let c = row(&r, "GC-01g");
    assert_eq!(c.verdict, Verdict::Fail);
    assert!(reasons_mention(c, "repl"), "reasons: {:?}", c.reasons);
}

/// Output does not depend on input order; two builds are identical.
#[test]
fn report_is_deterministic() {
    let a = build(&clean());
    let mut shuffled = clean();
    shuffled.cases.reverse();
    shuffled.cases.swap(2, 9);
    let b = build(&shuffled);
    assert_eq!(a, b);
    assert_eq!(a.summary_json(), b.summary_json());
    assert_eq!(a.markdown(), b.markdown());
    assert_eq!(build(&clean()).summary_json(), a.summary_json());
}

/// summary.json from a report is valid JSON with the exact shape, and bad
/// provenance (commit, digests) fails the run.
#[test]
fn report_summary_json_shape_and_provenance() {
    let r = build(&clean());
    let v = json_check::parse(&r.summary_json()).expect("valid JSON");
    assert_summary_shape(&v);
    assert_eq!(v.get("commit").and_then(Json::as_str), Some(COMMIT));
    assert_eq!(v.get("image_digests").and_then(Json::as_arr).unwrap().len(), 4);
    assert_eq!(v.get("pass").and_then(Json::as_bool), Some(true));
    assert_eq!(num(&v, "cases_total"), 14);
    assert_eq!(num(&v, "cases_pass"), 14);
    assert_eq!(num(&v, "shadow_diffs_total"), 1);
    assert_eq!(num(&v, "unexplained_shadow_diffs"), 0);
    assert_eq!(num(&v, "overhead_n"), 28);
    assert_eq!(num(&v, "overhead_p50_us"), 900);
    assert_eq!(num(&v, "overhead_p99_us"), 1_100);

    let mut input = clean();
    case_mut(&mut input, "GC-03b").actual.asks = 1;
    input.cases.retain(|c| c.id != "GC-01f");
    let v = json_check::parse(&build(&input).summary_json()).unwrap();
    assert_eq!(v.get("pass").and_then(Json::as_bool), Some(false));
    assert_eq!(
        (num(&v, "cases_pass"), num(&v, "cases_fail"), num(&v, "cases_missing")),
        (12, 1, 1)
    );

    let bad: [fn(&mut RunInput); 5] = [
        |i| i.commit = COMMIT.to_ascii_uppercase(),
        |i| i.commit = s(&COMMIT[..39]),
        |i| i.image_digests.clear(),
        |i| i.image_digests[1] = "a".repeat(64),
        |i| i.image_digests[2] = format!("sha256:{}", "g".repeat(64)),
    ];
    for (n, f) in bad.iter().enumerate() {
        let mut input = clean();
        f(&mut input);
        let r = build(&input);
        assert!(!r.pass, "bad provenance #{n} must fail");
        let v = json_check::parse(&r.summary_json()).unwrap();
        assert_eq!(v.get("pass").and_then(Json::as_bool), Some(false), "#{n}");
    }
}

/// report.md has a verdict row per case and per AT id; write_evidence
/// creates the directory, writes exactly summary.json + report.md with the
/// rendered text, and a second write is identical.
#[test]
fn report_markdown_and_write_evidence() {
    let mut input = clean();
    case_mut(&mut input, "GC-03b").actual.eyes = false;
    let r = build(&input);
    let md = r.markdown();
    for id in REQUIRED_CASES.iter().chain(AT_MAP.iter().map(|(a, _, _)| a)) {
        assert!(md.contains(id), "report.md lists {id}");
    }
    let line = |needle: &str| {
        md.lines()
            .filter(|l| l.contains(needle))
            .collect::<Vec<_>>()
    };
    assert!(line("GC-01a").iter().all(|l| l.contains("PASS") && !l.contains("FAIL")));
    assert!(line("GC-03b").iter().all(|l| l.contains("FAIL")));
    assert!(line("AT-FR-69-a").iter().any(|l| l.contains("FAIL")));
    assert!(line("AT-FR-70-a").iter().any(|l| l.contains("PASS")));

    let dir = std::env::temp_dir()
        .join(format!("u301-report-{}", std::process::id()))
        .join("evidence")
        .join("U3.01");
    let _ = std::fs::remove_dir_all(dir.parent().unwrap().parent().unwrap());
    r.write_evidence(&dir).expect("write_evidence");
    r.write_evidence(&dir).expect("write_evidence twice");
    let names: BTreeSet<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(names, [s("report.md"), s("summary.json")].into_iter().collect());
    assert_eq!(std::fs::read_to_string(dir.join("summary.json")).unwrap(), r.summary_json());
    assert_eq!(std::fs::read_to_string(dir.join("report.md")).unwrap(), md);
    std::fs::remove_dir_all(dir.parent().unwrap().parent().unwrap()).unwrap();
}
