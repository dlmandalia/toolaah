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
//!
//! STATUS: stub. Every function below panics until the report is written;
//! the tests are red on purpose (red-first, holdout lane).
#![allow(dead_code, unused_variables)]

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
    unimplemented!("U3.01 report::build (stub)")
}

impl Report {
    /// `summary.json`: `{"unit","commit","image_digests":[..],"pass",
    /// "numbers":{cases_total, cases_pass, cases_fail, cases_missing,
    /// shadow_diffs_total, unexplained_shadow_diffs, overhead_n,
    /// overhead_p50_us, overhead_p99_us, overhead_p999_us}}`, all numbers
    /// integers. Valid JSON.
    pub fn summary_json(&self) -> String {
        unimplemented!("U3.01 Report::summary_json (stub)")
    }

    /// `report.md`: one table row per case id and per AT id, each with its
    /// verdict word `PASS` / `FAIL` / `MISSING`, plus the numbers.
    pub fn markdown(&self) -> String {
        unimplemented!("U3.01 Report::markdown (stub)")
    }

    /// Writes `summary.json` and `report.md` into `dir` (created if absent).
    /// Writes nothing else.
    pub fn write_evidence(&self, dir: &Path) -> io::Result<()> {
        unimplemented!("U3.01 Report::write_evidence (stub)")
    }
}

#[cfg(test)]
mod json_check;
#[cfg(test)]
mod tests;
