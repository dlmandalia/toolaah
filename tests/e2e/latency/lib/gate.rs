//! Path gates (04-lld/03-w3.md §3; 03-hld-wa-path §1; NFR-1, NFR-2).

use super::hops::{CLOUD_HOP_BUDGET_MS, CODE_HOP_BUDGET_MS, budget_sum};
use super::path::LatencyPath;
use super::stats::{Histogram, MIN_N_P95, ms_ceil};

/// NFR-1: every WA reply strictly under 60 s.
pub const MAX_REPLY_MS: u64 = 60_000;

/// One path's gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gate {
    pub path: LatencyPath,
    /// p95 must be <= this.
    pub p95_limit_ms: u64,
    /// Planning budget; exceeding it is reported, not failed (PROVISIONAL).
    pub budget_ms: Option<u64>,
    /// Every sample must be strictly below this (NFR-1 max < 60 s).
    pub max_exclusive_ms: Option<u64>,
    pub min_n: usize,
}

/// The gate for `path`.
///
/// code 6 s (hop budget 2,550 ms), cloud 8 s (8,000 ms), local = cloud
/// window end + 12 s = 17.85 s, file 15 s (03-hld-wa-path §1); UI save
/// 300 ms (hop budget 240), re-allot shown 1.5 s (~680 ms), dashboard 1 s
/// (NFR-2; 04-lld/03-w3.md §3 U3.02c).
pub fn gate_for(path: LatencyPath) -> Gate {
    let (p95_limit_ms, budget_ms) = match path {
        LatencyPath::Code => (6_000, Some(budget_sum(&CODE_HOP_BUDGET_MS))),
        LatencyPath::Cloud => (8_000, Some(budget_sum(&CLOUD_HOP_BUDGET_MS))),
        LatencyPath::Local => (17_850, None),
        LatencyPath::File => (15_000, None),
        LatencyPath::UiSave => (300, Some(240)),
        LatencyPath::Reallot => (1_500, Some(680)),
        LatencyPath::Dashboard => (1_000, None),
    };
    Gate {
        path,
        p95_limit_ms,
        budget_ms,
        max_exclusive_ms: path.is_wa().then_some(MAX_REPLY_MS),
        min_n: MIN_N_P95,
    }
}

/// Why a gate failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateFailure {
    TooFewSamples { n: usize, min: usize },
    P95OverLimit { p95_us: u64, limit_ms: u64 },
    MaxReplyReached { max_us: u64, limit_ms: u64 },
    /// Messages with no usable latency (no reply, bad stamps).
    Incomplete { count: usize },
    /// Samples of another path handed to this gate.
    WrongPath { count: usize },
}

/// The result of one gate over one path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateReport {
    pub path: LatencyPath,
    /// Complete samples measured.
    pub n: usize,
    pub incomplete: usize,
    pub wrong_path: usize,
    pub p50_us: Option<u64>,
    pub p95_us: Option<u64>,
    pub p99_us: Option<u64>,
    pub p99_indicative: bool,
    pub max_us: Option<u64>,
    pub over_budget: bool,
    pub failures: Vec<GateFailure>,
}

impl GateReport {
    pub fn pass(&self) -> bool {
        self.failures.is_empty()
    }
    pub fn p50_ms(&self) -> Option<u64> {
        self.p50_us.map(ms_ceil)
    }
    pub fn p95_ms(&self) -> Option<u64> {
        self.p95_us.map(ms_ceil)
    }
    pub fn max_ms(&self) -> Option<u64> {
        self.max_us.map(ms_ceil)
    }
}

/// Applies `gate` to complete latencies (µs) plus counts of incomplete and
/// wrong-path samples.
pub fn evaluate_latencies(
    gate: &Gate,
    latencies_us: &[u64],
    incomplete: usize,
    wrong_path: usize,
) -> GateReport {
    let h = Histogram::from_us(latencies_us.iter().copied());
    let n = h.n();
    let (p95_us, max_us) = (h.p95(), h.max());
    let mut failures = Vec::new();
    if n < gate.min_n {
        failures.push(GateFailure::TooFewSamples { n, min: gate.min_n });
    }
    if let Some(p95) = p95_us
        && p95 > gate.p95_limit_ms.saturating_mul(1_000)
    {
        failures.push(GateFailure::P95OverLimit {
            p95_us: p95,
            limit_ms: gate.p95_limit_ms,
        });
    }
    if let (Some(max), Some(limit)) = (max_us, gate.max_exclusive_ms)
        && max >= limit.saturating_mul(1_000)
    {
        failures.push(GateFailure::MaxReplyReached {
            max_us: max,
            limit_ms: limit,
        });
    }
    if incomplete > 0 {
        failures.push(GateFailure::Incomplete { count: incomplete });
    }
    if wrong_path > 0 {
        failures.push(GateFailure::WrongPath { count: wrong_path });
    }
    let over_budget = match (p95_us, gate.budget_ms) {
        (Some(p95), Some(budget)) => p95 > budget.saturating_mul(1_000),
        _ => false,
    };
    GateReport {
        path: gate.path,
        n,
        incomplete,
        wrong_path,
        p50_us: h.p50(),
        p95_us,
        p99_us: h.p99(),
        p99_indicative: h.p99_indicative(),
        max_us,
        over_budget,
        failures,
    }
}
