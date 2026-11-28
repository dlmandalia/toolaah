//! M36 U3.02c latency suites: UI save, re-allot, dashboard (NFR-2).
//! Sources: 04-lld/03-w3.md §3 (gate), §5 (budget); 04-lld/00-walkthrough.md
//! §2 and §4 (hops, clock points, hard caps); 04-lld/01-budgets-core.md M12
//! (re-allot slice 700 ms = 50+50+300+250+50, expected ~680); 02-prd NFR-2.
//! Holdout-writer only (03-w3 §1.2; ADR-024 ruling on #168).
//!
//! Contract: one latency run's samples go in (UI save durations, re-allot
//! clock points, dashboard durations, plus the commit and image digests);
//! per-flow nearest-rank percentiles, the re-allot hop breakdown, a verdict
//! with reasons and `summary.json {unit, commit, image_digests[], pass,
//! numbers{}}` (03-w3 §1.3) come out. No clock is read here: the samples are
//! measured elsewhere (M35 clock points on the PC stack, after U2.00).
//!
//! Rules (the tests in `tests.rs` pin each one):
//! - Percentiles use nearest rank: rank = ceil(permille * n / 1000), min 1,
//!   on the sorted samples; input order does not matter. `max` is the
//!   largest sample. With no samples every field is 0.
//! - Each flow needs at least [`MIN_SAMPLES`] valid samples (03-w3 §3, §5:
//!   n >= 200); fewer fails the run with [`Reason::TooFewSamples`].
//! - Limits are inclusive (a value equal to the limit passes):
//!   save p95 <= 240 ms and p99 <= 300 ms; re-allot (t_commit -> t_visible)
//!   p95 <= 700 ms; dashboard p95 <= 1 s; and no single sample above the
//!   hard cap: save 1.5 s, re-allot 3 s, dashboard 3 s (walkthrough §4).
//! - Re-allot hops come from the G7 points in order: pickup = t_pickup -
//!   t_commit, snapshot = t_solve0 - t_pickup, solve = t_solve1 - t_solve0,
//!   alloc txn = t_alloc_commit - t_solve1, fan-out = t_visible -
//!   t_alloc_commit. A point earlier than the one before it makes that
//!   sample invalid ([`SampleError::NonMonotonic`], first bad hop, 0-based
//!   sample index); it is left out of the stats and fails the run. Equal
//!   points (a 0 µs hop) are valid.
//! - `hop_p95_sum_us` is the sum of the five per-hop p95s (the LLD "hop
//!   sum", expected ~680 ms). It is reported, not gated; the gate is the
//!   end-to-end p95.
//! - `commit` is 40 lowercase hex; every image digest is `sha256:` + 64
//!   lowercase hex; at least one digest. Anything else fails the run.
//! - `summary.json` is the same bytes for the same samples in any order.
//!
//! STATUS: stub. Every function below panics until the suite is written;
//! the tests are red on purpose (red-first, holdout lane).
#![allow(dead_code, unused_variables)]

/// Unit id written into `summary.json`.
pub const UNIT: &str = "U3.02c";

/// Minimum valid samples per flow (03-w3 §3, §5: n >= 200).
pub const MIN_SAMPLES: u64 = 200;

/// UI save p95 limit, µs (03-w3 §3; hops 20+10+200+10).
pub const SAVE_P95_US: u64 = 240_000;
/// UI save p99 limit, µs (03-w3 §3; NFR-2 cap 300 ms).
pub const SAVE_P99_US: u64 = 300_000;
/// UI save hard cap per sample, µs (walkthrough §4).
pub const SAVE_HARD_US: u64 = 1_500_000;

/// Re-allot t_commit -> t_visible p95 limit, µs (HLD figure ~700; M12
/// slice budget 700 ms).
pub const REALLOT_P95_US: u64 = 700_000;
/// Re-allot hard cap per sample, µs (walkthrough §4; 01-budgets-core M12).
pub const REALLOT_HARD_US: u64 = 3_000_000;
/// Expected re-allot hop sum at p95, µs: 50+50+300+250+30 (walkthrough §4).
pub const REALLOT_EXPECTED_HOP_SUM_US: u64 = 680_000;

/// Dashboard p95 limit, µs (03-w3 §3; NFR-2).
pub const DASHBOARD_P95_US: u64 = 1_000_000;
/// Dashboard hard cap per sample, µs (walkthrough §4).
pub const DASHBOARD_HARD_US: u64 = 3_000_000;

/// Integer keys `summary.json.numbers` must hold (more are allowed).
pub const REQUIRED_NUMBER_KEYS: [&str; 21] = [
    "save_n",
    "save_p50_us",
    "save_p95_us",
    "save_p99_us",
    "save_max_us",
    "reallot_n",
    "reallot_p50_us",
    "reallot_p95_us",
    "reallot_p99_us",
    "reallot_max_us",
    "reallot_pickup_p95_us",
    "reallot_snapshot_p95_us",
    "reallot_solve_p95_us",
    "reallot_alloc_txn_p95_us",
    "reallot_fanout_p95_us",
    "reallot_hop_p95_sum_us",
    "dashboard_n",
    "dashboard_p50_us",
    "dashboard_p95_us",
    "dashboard_p99_us",
    "dashboard_max_us",
];

/// The three measured UI flows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Flow {
    Save,
    Reallot,
    Dashboard,
}

/// Where each flow is driven and observed, as prototype selectors
/// (`design/prototype/screens/index.html`). The browser run (U3.03) and the
/// PC-stack run use these; the timings come from M35 clock points, not from
/// the browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    pub flow: Flow,
    /// Prototype screen title.
    pub screen: &'static str,
    /// Element that starts the measured action.
    pub trigger: &'static str,
    /// Element whose update ends it.
    pub done: &'static str,
}

/// One target per flow, in [`Flow`] order.
pub const TARGETS: [Target; 3] = [
    Target {
        flow: Flow::Save,
        screen: "Silver Ledger",
        trigger: "#modal",
        done: "#toast",
    },
    Target {
        flow: Flow::Reallot,
        screen: "Deliveries",
        trigger: "#ledgerRows",
        done: "#content",
    },
    Target {
        flow: Flow::Dashboard,
        screen: "Overview",
        trigger: "#nav",
        done: "#content",
    },
];

/// The five re-allot hops, in clock order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Hop {
    Pickup,
    Snapshot,
    Solve,
    AllocTxn,
    Fanout,
}

/// Hops in clock order; index i of `hop_p95_us` is `HOPS[i]`.
pub const HOPS: [Hop; 5] = [
    Hop::Pickup,
    Hop::Snapshot,
    Hop::Solve,
    Hop::AllocTxn,
    Hop::Fanout,
];

/// G7 clock points of one re-allot, µs on one run clock (db-ledger §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReallotPoints {
    pub t_commit_us: u64,
    pub t_pickup_us: u64,
    pub t_solve0_us: u64,
    pub t_solve1_us: u64,
    pub t_alloc_commit_us: u64,
    pub t_visible_us: u64,
}

/// One re-allot split into hops, µs. `total_us` = t_visible - t_commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReallotHops {
    pub pickup_us: u64,
    pub snapshot_us: u64,
    pub solve_us: u64,
    pub alloc_txn_us: u64,
    pub fanout_us: u64,
    pub total_us: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleError {
    /// The hop's end point is earlier than its start point.
    NonMonotonic { index: usize, hop: Hop },
}

/// Nearest-rank stats, µs; all 0 when `n == 0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Percentiles {
    pub n: u64,
    pub p50_us: u64,
    pub p95_us: u64,
    pub p99_us: u64,
    pub max_us: u64,
}

/// Why a run failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    TooFewSamples {
        flow: Flow,
        n: u64,
    },
    P95Over {
        flow: Flow,
        p95_us: u64,
        limit_us: u64,
    },
    P99Over {
        flow: Flow,
        p99_us: u64,
        limit_us: u64,
    },
    HardOver {
        flow: Flow,
        max_us: u64,
        limit_us: u64,
    },
    InvalidSample(SampleError),
    BadCommit(String),
    NoImageDigests,
    BadImageDigest(String),
}

/// Everything one run hands to the suite.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RunInput {
    pub commit: String,
    pub image_digests: Vec<String>,
    /// UI save t2 -> t6 per request, µs.
    pub save_us: Vec<u64>,
    pub reallot: Vec<ReallotPoints>,
    /// Dashboard request -> response per open, µs.
    pub dashboard_us: Vec<u64>,
}

/// Verdict of the save or dashboard flow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowReport {
    pub flow: Flow,
    pub stats: Percentiles,
    pub pass: bool,
}

/// Verdict of the re-allot flow. `stats` is over `total_us` of valid samples.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReallotReport {
    pub stats: Percentiles,
    /// Per-hop p95 in [`HOPS`] order.
    pub hop_p95_us: [u64; 5],
    pub hop_p95_sum_us: u64,
    pub pass: bool,
}

/// The whole run. `pass` is true only if every flow passes and the
/// provenance is valid; then `reasons` is empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub commit: String,
    pub image_digests: Vec<String>,
    pub save: FlowReport,
    pub reallot: ReallotReport,
    pub dashboard: FlowReport,
    pub reasons: Vec<Reason>,
    pub pass: bool,
}

/// Nearest-rank p50/p95/p99/max of `samples_us` (any order).
pub fn percentiles(samples_us: &[u64]) -> Percentiles {
    unimplemented!("U3.02c percentiles")
}

/// Splits one re-allot (sample `index` of the run) into hops.
pub fn reallot_hops(index: usize, points: &ReallotPoints) -> Result<ReallotHops, SampleError> {
    unimplemented!("U3.02c reallot_hops")
}

/// Applies the 03-w3 §3 gate to one run.
pub fn evaluate(input: &RunInput) -> Report {
    unimplemented!("U3.02c evaluate")
}

impl Report {
    /// `summary.json {unit, commit, image_digests[], pass, numbers{}}`;
    /// digests in input order; `numbers` holds [`REQUIRED_NUMBER_KEYS`].
    pub fn summary_json(&self) -> String {
        unimplemented!("U3.02c summary_json")
    }
}

#[cfg(test)]
mod json;
#[cfg(test)]
mod samples;
#[cfg(test)]
mod tests;
