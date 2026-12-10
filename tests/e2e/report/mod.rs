//! M36 U3.01 golden WA replay report (04-lld/03-w3.md §3, §5; layout
//! 02-layout-w2w3.md §3). Holdout-writer only (03-w3 §1.2).
//!
//! Contract: the per-case results of one full golden replay run (corpus
//! U2.21, runner U2.22, `compose.test.yml`, fake clock) go in; a verdict
//! per golden case, a verdict per acceptance test id, the unexplained
//! shadow-diff count (GC-10a) and the harness overhead percentiles come out,
//! rendered as `report.md` and `summary.json {unit, commit, image_digests[],
//! pass, numbers{}}` (03-w3 §1.3).
//!
//! Rules (the tests in `tests.rs` pin each one):
//! - Every id in [`REQUIRED_CASES`] must appear exactly once in the input.
//!   A missing id is [`Verdict::Missing`]; a duplicated id is
//!   [`Verdict::Fail`]. Either makes the run fail.
//! - A case passes only if writes match as a multiset (order ignored, counts
//!   not), the ask count is equal, eyes are equal, and the reply rule holds:
//!   `reply_contains = None` means no reply at all; `Some(s)` means at least
//!   one reply contains `s`.
//! - A shadow diff is unexplained when its `reason` is `None` or blank.
//!   The gate is 0 unexplained (GC-10a, FR-41).
//! - Harness overhead percentiles use nearest rank on the per-message
//!   samples (rank = ceil(permille * n / 1000), min 1). Budget, inclusive:
//!   p50 <= 5 ms, p99 <= 20 ms, p99.9 <= 50 ms (03-w3 §5). No samples fails.
//! - `commit` is 40 lowercase hex; every image digest is `sha256:` + 64
//!   lowercase hex; at least one digest. Anything else fails the run.
//! - Rows are in [`REQUIRED_CASES`] / [`AT_MAP`] order, so the output does
//!   not depend on input order and two builds of one input are identical.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

/// Unit id written into `summary.json`.
pub const UNIT: &str = "U3.01";

/// Golden WA replay cases (07-test-plan §3; corpus scope 02-w2-ops §6),
/// in report order.
pub const REQUIRED_CASES: [&str; 14] = [
    "GC-01a", "GC-01b", "GC-01c", "GC-01d", "GC-01e", "GC-01f", "GC-01g", "GC-01h", "GC-01i",
    "GC-02", "GC-03a", "GC-03b", "GC-04a", "GC-04b",
];

/// Pseudo case id of the 5-day shadow check (GC-10a); its verdict comes from
/// the shadow diffs, not from a replayed case.
pub const SHADOW_CASE: &str = "GC-10a";

/// Acceptance test id -> (FR id, golden cases that decide it), in report
/// order. Sources: 07-test-plan §2 rows and PRD acceptance text
/// (FR-108 '150169' is GC-01e; the bare '149450' is GC-01h).
pub const AT_MAP: [(&str, &str, &[&str]); 7] = [
    ("AT-FR-7-a", "FR-7", &["GC-03a"]),
    ("AT-FR-68-a", "FR-68", &["GC-03a"]),
    ("AT-FR-69-a", "FR-69", &["GC-03b"]),
    ("AT-FR-70-a", "FR-70", &["GC-02"]),
    ("AT-FR-71-a", "FR-71", &["GC-02"]),
    ("AT-FR-108-a", "FR-108", &["GC-01e", "GC-01h"]),
    ("AT-FR-41-a", "FR-41", &[SHADOW_CASE]),
];

/// Harness overhead budget per replayed message, microseconds (03-w3 §5).
pub const BUDGET_P50_US: u64 = 5_000;
pub const BUDGET_P99_US: u64 = 20_000;
pub const BUDGET_P999_US: u64 = 50_000;

/// What the corpus says one case must produce.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Expected {
    /// Canonical write descriptors (one per DB row written), any order.
    pub writes: Vec<String>,
    /// Group asks sent.
    pub asks: u32,
    /// `None`: no reply at all. `Some(s)`: some reply contains `s`.
    pub reply_contains: Option<String>,
    /// Eyes reaction sent.
    pub eyes: bool,
}

/// What the stub and the DB recorded for one case.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Actual {
    pub writes: Vec<String>,
    pub asks: u32,
    pub replies: Vec<String>,
    pub eyes: bool,
}

/// One replayed golden case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseResult {
    pub id: String,
    pub expected: Expected,
    pub actual: Actual,
    /// Harness overhead of each replayed message, microseconds.
    pub overhead_us: Vec<u64>,
}

/// One shadow diff row (GC-10 CSV: id, field, db, sheet, reason).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShadowDiff {
    pub booking_id: String,
    pub field: String,
    pub db: String,
    pub sheet: String,
    /// Logged edit or ruling that explains the diff; `None`/blank = unexplained.
    pub reason: Option<String>,
}

/// Everything one run hands to the report.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RunInput {
    pub commit: String,
    pub image_digests: Vec<String>,
    pub cases: Vec<CaseResult>,
    pub shadow: Vec<ShadowDiff>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Fail,
    Missing,
}

/// Verdict of one golden case; `reasons` is empty on Pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseRow {
    pub id: String,
    pub verdict: Verdict,
    pub reasons: Vec<String>,
}

/// Verdict of one acceptance test id: Pass only if every mapped case passes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtRow {
    pub at_id: String,
    pub fr: String,
    pub cases: Vec<String>,
    pub verdict: Verdict,
}

/// Nearest-rank overhead percentiles, microseconds; all 0 when `n == 0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Overhead {
    pub n: u64,
    pub p50_us: u64,
    pub p99_us: u64,
    pub p999_us: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub unit: String,
    pub commit: String,
    pub image_digests: Vec<String>,
    /// One row per [`REQUIRED_CASES`] id, in that order.
    pub cases: Vec<CaseRow>,
    /// One row per [`AT_MAP`] entry, in that order.
    pub at_rows: Vec<AtRow>,
    pub shadow_diffs_total: u64,
    pub unexplained_shadow_diffs: u64,
    pub overhead: Overhead,
    pub pass: bool,
}

/// Builds the report. Pure: reads no file, clock or environment.
pub fn build(input: &RunInput) -> Report {
    let cases: Vec<CaseRow> = REQUIRED_CASES
        .iter()
        .map(|id| case_row(id, input.cases.iter().filter(|c| c.id == *id).collect()))
        .collect();
    let shadow_diffs_total = input.shadow.len() as u64;
    let unexplained_shadow_diffs = input
        .shadow
        .iter()
        .filter(|d| d.reason.as_deref().is_none_or(|r| r.trim().is_empty()))
        .count() as u64;
    let at_rows: Vec<AtRow> = AT_MAP
        .iter()
        .map(|(at_id, fr, ids)| {
            let pass = ids.iter().all(|id| {
                if *id == SHADOW_CASE {
                    unexplained_shadow_diffs == 0
                } else {
                    cases
                        .iter()
                        .any(|c| c.id == *id && c.verdict == Verdict::Pass)
                }
            });
            AtRow {
                at_id: (*at_id).to_string(),
                fr: (*fr).to_string(),
                cases: ids.iter().map(|id| (*id).to_string()).collect(),
                verdict: if pass { Verdict::Pass } else { Verdict::Fail },
            }
        })
        .collect();
    let mut samples: Vec<u64> = input
        .cases
        .iter()
        .flat_map(|c| c.overhead_us.iter().copied())
        .collect();
    samples.sort_unstable();
    let overhead = Overhead {
        n: samples.len() as u64,
        p50_us: nearest_rank(&samples, 500),
        p99_us: nearest_rank(&samples, 990),
        p999_us: nearest_rank(&samples, 999),
    };
    let pass = cases.iter().all(|c| c.verdict == Verdict::Pass)
        && at_rows.iter().all(|a| a.verdict == Verdict::Pass)
        && unexplained_shadow_diffs == 0
        && overhead.n > 0
        && overhead.p50_us <= BUDGET_P50_US
        && overhead.p99_us <= BUDGET_P99_US
        && overhead.p999_us <= BUDGET_P999_US
        && is_lower_hex(&input.commit, 40)
        && !input.image_digests.is_empty()
        && input.image_digests.iter().all(|d| {
            d.strip_prefix("sha256:")
                .is_some_and(|h| is_lower_hex(h, 64))
        });
    Report {
        unit: UNIT.to_string(),
        commit: input.commit.clone(),
        image_digests: input.image_digests.clone(),
        cases,
        at_rows,
        shadow_diffs_total,
        unexplained_shadow_diffs,
        overhead,
        pass,
    }
}

/// Verdict of one required case from every input row carrying its id.
fn case_row(id: &str, found: Vec<&CaseResult>) -> CaseRow {
    let (verdict, reasons) = match found.as_slice() {
        [] => (Verdict::Missing, vec!["case not in run".to_string()]),
        [c] => {
            let reasons = compare(&c.expected, &c.actual);
            let verdict = if reasons.is_empty() {
                Verdict::Pass
            } else {
                Verdict::Fail
            };
            (verdict, reasons)
        }
        many => (
            Verdict::Fail,
            vec![format!("case appears {} times", many.len())],
        ),
    };
    CaseRow {
        id: id.to_string(),
        verdict,
        reasons,
    }
}

/// Reasons `actual` differs from `expected`; empty when they match.
fn compare(expected: &Expected, actual: &Actual) -> Vec<String> {
    let mut reasons = Vec::new();
    if multiset(&expected.writes) != multiset(&actual.writes) {
        reasons.push(format!(
            "writes differ: expected {:?}, got {:?}",
            expected.writes, actual.writes
        ));
    }
    if expected.asks != actual.asks {
        reasons.push(format!(
            "asks: expected {}, got {}",
            expected.asks, actual.asks
        ));
    }
    if expected.eyes != actual.eyes {
        reasons.push(format!(
            "eyes: expected {}, got {}",
            expected.eyes, actual.eyes
        ));
    }
    match &expected.reply_contains {
        None if !actual.replies.is_empty() => {
            reasons.push(format!("replies: expected none, got {:?}", actual.replies));
        }
        Some(want) if !actual.replies.iter().any(|r| r.contains(want.as_str())) => {
            reasons.push(format!(
                "replies: none contains {want:?}, got {:?}",
                actual.replies
            ));
        }
        _ => {}
    }
    reasons
}

fn multiset(items: &[String]) -> BTreeMap<&str, usize> {
    let mut m = BTreeMap::new();
    for i in items {
        *m.entry(i.as_str()).or_insert(0) += 1;
    }
    m
}

/// Nearest-rank percentile of sorted `samples`; 0 when empty.
fn nearest_rank(samples: &[u64], permille: u64) -> u64 {
    let n = samples.len() as u64;
    if n == 0 {
        return 0;
    }
    let rank = (permille * n).div_ceil(1000).max(1);
    samples[(rank - 1) as usize]
}

fn is_lower_hex(v: &str, len: usize) -> bool {
    v.len() == len
        && v.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn verdict_word(v: Verdict) -> &'static str {
    match v {
        Verdict::Pass => "PASS",
        Verdict::Fail => "FAIL",
        Verdict::Missing => "MISSING",
    }
}

/// JSON string literal with the escapes RFC 8259 requires.
fn json_str(v: &str) -> String {
    let mut out = String::with_capacity(v.len() + 2);
    out.push('"');
    for c in v.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Markdown table cell: pipes and line breaks would break the row.
fn md_cell(v: &str) -> String {
    v.replace('|', "\\|").replace(['\n', '\r'], " ")
}

impl Report {
    /// `summary.json`: `{"unit","commit","image_digests":[..],"pass",
    /// "numbers":{cases_total, cases_pass, cases_fail, cases_missing,
    /// shadow_diffs_total, unexplained_shadow_diffs, overhead_n,
    /// overhead_p50_us, overhead_p99_us, overhead_p999_us}}`, all numbers
    /// integers. Valid JSON.
    pub fn summary_json(&self) -> String {
        let count = |v: Verdict| self.cases.iter().filter(|c| c.verdict == v).count();
        let digests: Vec<String> = self.image_digests.iter().map(|d| json_str(d)).collect();
        let numbers = [
            ("cases_total", self.cases.len() as u64),
            ("cases_pass", count(Verdict::Pass) as u64),
            ("cases_fail", count(Verdict::Fail) as u64),
            ("cases_missing", count(Verdict::Missing) as u64),
            ("shadow_diffs_total", self.shadow_diffs_total),
            ("unexplained_shadow_diffs", self.unexplained_shadow_diffs),
            ("overhead_n", self.overhead.n),
            ("overhead_p50_us", self.overhead.p50_us),
            ("overhead_p99_us", self.overhead.p99_us),
            ("overhead_p999_us", self.overhead.p999_us),
        ];
        let numbers: Vec<String> = numbers
            .iter()
            .map(|(k, v)| format!("    {}: {v}", json_str(k)))
            .collect();
        format!(
            "{{\n  \"unit\": {},\n  \"commit\": {},\n  \"image_digests\": [{}],\n  \"pass\": {},\n  \"numbers\": {{\n{}\n  }}\n}}\n",
            json_str(&self.unit),
            json_str(&self.commit),
            digests.join(", "),
            self.pass,
            numbers.join(",\n")
        )
    }

    /// `report.md`: one table row per case id and per AT id, each with its
    /// verdict word `PASS` / `FAIL` / `MISSING`, plus the numbers.
    pub fn markdown(&self) -> String {
        let mut md = format!(
            "# {} golden WA replay report\n\nCommit: `{}`\n\nImage digests:\n\n",
            self.unit, self.commit
        );
        for d in &self.image_digests {
            md.push_str(&format!("- `{d}`\n"));
        }
        md.push_str(&format!(
            "\nRun: {}\n\n## Golden cases\n\n",
            if self.pass { "PASS" } else { "FAIL" }
        ));
        md.push_str("| Case | Verdict | Reasons |\n|---|---|---|\n");
        for c in &self.cases {
            md.push_str(&format!(
                "| {} | {} | {} |\n",
                c.id,
                verdict_word(c.verdict),
                md_cell(&c.reasons.join("; "))
            ));
        }
        md.push_str("\n## Acceptance tests\n\n| AT | FR | Cases | Verdict |\n|---|---|---|---|\n");
        for a in &self.at_rows {
            md.push_str(&format!(
                "| {} | {} | {} | {} |\n",
                a.at_id,
                a.fr,
                a.cases.join(", "),
                verdict_word(a.verdict)
            ));
        }
        md.push_str(&format!(
            "\n## Numbers\n\n| Number | Value | Budget |\n|---|---|---|\n\
             | Shadow diffs (GC-10a) | {} | |\n\
             | Unexplained shadow diffs (GC-10a) | {} | 0 |\n\
             | Overhead samples | {} | > 0 |\n\
             | Overhead p50 us | {} | <= {BUDGET_P50_US} |\n\
             | Overhead p99 us | {} | <= {BUDGET_P99_US} |\n\
             | Overhead p99.9 us | {} | <= {BUDGET_P999_US} |\n",
            self.shadow_diffs_total,
            self.unexplained_shadow_diffs,
            self.overhead.n,
            self.overhead.p50_us,
            self.overhead.p99_us,
            self.overhead.p999_us
        ));
        md
    }

    /// Writes `summary.json` and `report.md` into `dir` (created if absent).
    /// Writes nothing else.
    pub fn write_evidence(&self, dir: &Path) -> io::Result<()> {
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join("summary.json"), self.summary_json())?;
        std::fs::write(dir.join("report.md"), self.markdown())
    }
}

#[cfg(test)]
mod json_check;
#[cfg(test)]
mod tests;
