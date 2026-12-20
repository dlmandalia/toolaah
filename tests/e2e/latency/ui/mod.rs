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
//! numbers{}}` (03-w3 §1.3) come out. `evaluate` reads no clock; the
//! samples come from one of two sources:
//!
//! - `samples.rs`: sample sets defined by this unit, for the unit tests.
//! - [`real_clock::RealClockDriver`] (CR-173, CR-181): the PC stack on the
//!   real clock, through the [`real_clock::CorePort`] seam. Save is one
//!   `PATCH /v1/trades/{id}` on a throwaway trade with the UI's headers
//!   and dashboard one `GET /v1/dashboard`, both timed client-side,
//!   request sent to response read: the stack records no M35 save
//!   t2 -> t6 points, so this is the fallback (`evidence/CR-173/defects.md`).
//!   Re-allot creates and saves one more throwaway trade per sample; the
//!   create and the save each write their own `reallot` outbox row and
//!   wake the worker (CR-185). The driver writes nothing to the DB: through
//!   the real port ([`real_clock::StackCore`]) it only reads the G7 points
//!   core wrote to `metric_latency`. A row is matched as the multiset
//!   difference of the `path = 'reallot'` rows before a write and after the
//!   wait (the table has no trade or version column, so samples run one at
//!   a time). The create-row wait comes first: the driver waits for the
//!   create's own `ok` row ([`real_clock::create_from_rows`]), then re-reads
//!   the trade with `GET /v1/trades/{id}` (`reallot_state` `DONE`), because
//!   that re-allot bumps `trade.version`, and only then takes the baseline
//!   and sends the PATCH with the re-read version.
//!   [`real_clock::sample_from_rows`] keeps exactly one new `ok` row with
//!   six non-null, non-negative points unchanged and fails the sample
//!   otherwise. Two guards stop the run as `Unsupported`: no row for the
//!   first sample (the stack did not pick up the product's row, e.g. core
//!   on the `FakeClock`), and a `t_commit` not after the previous valid
//!   sample's (core's clock does not move with real time). The DB is
//!   `replay::addrs::db_addr()` (`TOOLAAH_REPLAY_DB_ADDR`, e.g. the
//!   scratch Postgres container) as `toolaah_app`, password from `tests/.secrets/pg_app_password`. Its
//!   self-tests (`real_clock_tests.rs`) use a fake core and timer and need
//!   no stack or DB. It never touches `/v1/test/clock`.
//!
//! The live test `live::u3_02c_real_clock` is `#[ignore]`d. It takes the
//! stack lock, waits for core health, makes `SAMPLE_N` attempts per flow
//! (save, dashboard, then re-allot; no retry, no top-up), prints attempts,
//! valid n, incompletes with reasons, p50/p95/p99/max, how re-allot was
//! triggered, the re-allot hop p95s and the report reasons, and writes
//! `summary_json()` to the file named by `U302C_SUMMARY_OUT`, also when
//! the run fails. The commit comes from `U302C_COMMIT`, the
//! comma-separated image digests from `U302C_IMAGE_DIGESTS`, and the
//! counterparty's legal entity from `U302C_LEGAL_ENTITY_ID` (the stack
//! seeds none). It fails on `Unsupported` or a failed gate and never
//! writes into `evidence/U3.02c/`. Live run, from the repo root:
//!
//! ```text
//! bash tests/stack-secrets.sh
//! bash deploy/images/test/build.sh
//! docker compose -f compose.test.yml --profile full up -d --wait
//! TOOLAAH_REPLAY_DB_ADDR=<pg ip:port> \
//!   U302C_COMMIT=<sha> U302C_IMAGE_DIGESTS=<a,b,..> U302C_SUMMARY_OUT=<file> \
//!   U302C_LEGAL_ENTITY_ID=<id> \
//!   cargo test -p toolaah-e2e latency_ui::ui::live -- --ignored --nocapture
//! docker compose -f compose.test.yml --profile full down -v
//! ```
//!
//! `evidence/CR-181/run.sh` does this on a scratch compose project. The
//! U3.02c evidence (`evidence/U3.02c/{linux.log,windows.log,summary.json}`)
//! comes only from a passing real run on both OSes; no run here writes it.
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
//! STATUS: implemented (decider ruling option (a), feedback-1, 04-12).
//! Reason order in a report: save, re-allot (invalid samples first),
//! dashboard; per flow too-few, p95, p99, hard cap; then provenance.
#![allow(dead_code)]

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
    if samples_us.is_empty() {
        return Percentiles::default();
    }
    let mut sorted = samples_us.to_vec();
    sorted.sort_unstable();
    let n = sorted.len();
    let at = |permille: usize| -> u64 {
        // rank = ceil(permille * n / 1000), min 1, 1-based.
        let rank = (permille * n).div_ceil(1000).clamp(1, n);
        sorted[rank - 1]
    };
    Percentiles {
        n: n as u64,
        p50_us: at(500),
        p95_us: at(950),
        p99_us: at(990),
        max_us: sorted[n - 1],
    }
}

/// Splits one re-allot (sample `index` of the run) into hops.
pub fn reallot_hops(index: usize, points: &ReallotPoints) -> Result<ReallotHops, SampleError> {
    let chain = [
        points.t_commit_us,
        points.t_pickup_us,
        points.t_solve0_us,
        points.t_solve1_us,
        points.t_alloc_commit_us,
        points.t_visible_us,
    ];
    let mut d = [0u64; 5];
    for (i, hop) in HOPS.iter().enumerate() {
        d[i] = chain[i + 1]
            .checked_sub(chain[i])
            .ok_or(SampleError::NonMonotonic { index, hop: *hop })?;
    }
    Ok(ReallotHops {
        pickup_us: d[0],
        snapshot_us: d[1],
        solve_us: d[2],
        alloc_txn_us: d[3],
        fanout_us: d[4],
        total_us: points.t_visible_us - points.t_commit_us,
    })
}

/// Gate checks shared by the three flows. Reason order per flow:
/// too few samples, p95, p99, hard cap.
fn gate(
    flow: Flow,
    stats: &Percentiles,
    p95_limit: u64,
    p99_limit: Option<u64>,
    hard: u64,
    reasons: &mut Vec<Reason>,
) -> bool {
    let before = reasons.len();
    if stats.n < MIN_SAMPLES {
        reasons.push(Reason::TooFewSamples { flow, n: stats.n });
    }
    if stats.p95_us > p95_limit {
        reasons.push(Reason::P95Over {
            flow,
            p95_us: stats.p95_us,
            limit_us: p95_limit,
        });
    }
    if let Some(limit) = p99_limit
        && stats.p99_us > limit
    {
        reasons.push(Reason::P99Over {
            flow,
            p99_us: stats.p99_us,
            limit_us: limit,
        });
    }
    if stats.max_us > hard {
        reasons.push(Reason::HardOver {
            flow,
            max_us: stats.max_us,
            limit_us: hard,
        });
    }
    reasons.len() == before
}

fn is_lower_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Applies the 03-w3 §3 gate to one run.
pub fn evaluate(input: &RunInput) -> Report {
    let mut reasons = Vec::new();

    // Save.
    let save_stats = percentiles(&input.save_us);
    let save_pass = gate(
        Flow::Save,
        &save_stats,
        SAVE_P95_US,
        Some(SAVE_P99_US),
        SAVE_HARD_US,
        &mut reasons,
    );

    // Re-allot: invalid samples are reported first and left out of the stats.
    let before = reasons.len();
    let mut valid: Vec<ReallotHops> = Vec::with_capacity(input.reallot.len());
    for (i, p) in input.reallot.iter().enumerate() {
        match reallot_hops(i, p) {
            Ok(h) => valid.push(h),
            Err(e) => reasons.push(Reason::InvalidSample(e)),
        }
    }
    let totals: Vec<u64> = valid.iter().map(|h| h.total_us).collect();
    let reallot_stats = percentiles(&totals);
    let hop_values: [fn(&ReallotHops) -> u64; 5] = [
        |h| h.pickup_us,
        |h| h.snapshot_us,
        |h| h.solve_us,
        |h| h.alloc_txn_us,
        |h| h.fanout_us,
    ];
    let mut hop_p95_us = [0u64; 5];
    for (slot, get) in hop_p95_us.iter_mut().zip(hop_values) {
        let v: Vec<u64> = valid.iter().map(get).collect();
        *slot = percentiles(&v).p95_us;
    }
    let hop_p95_sum_us = hop_p95_us.iter().fold(0u64, |a, v| a.saturating_add(*v));
    let gate_ok = gate(
        Flow::Reallot,
        &reallot_stats,
        REALLOT_P95_US,
        None,
        REALLOT_HARD_US,
        &mut reasons,
    );
    let reallot_pass = gate_ok && reasons.len() == before;

    // Dashboard.
    let dashboard_stats = percentiles(&input.dashboard_us);
    let dashboard_pass = gate(
        Flow::Dashboard,
        &dashboard_stats,
        DASHBOARD_P95_US,
        None,
        DASHBOARD_HARD_US,
        &mut reasons,
    );

    // Provenance.
    if !is_lower_hex(&input.commit, 40) {
        reasons.push(Reason::BadCommit(input.commit.clone()));
    }
    if input.image_digests.is_empty() {
        reasons.push(Reason::NoImageDigests);
    }
    for d in &input.image_digests {
        let ok = d
            .strip_prefix("sha256:")
            .is_some_and(|hex| is_lower_hex(hex, 64));
        if !ok {
            reasons.push(Reason::BadImageDigest(d.clone()));
        }
    }

    let pass = reasons.is_empty();
    Report {
        commit: input.commit.clone(),
        image_digests: input.image_digests.clone(),
        save: FlowReport {
            flow: Flow::Save,
            stats: save_stats,
            pass: save_pass,
        },
        reallot: ReallotReport {
            stats: reallot_stats,
            hop_p95_us,
            hop_p95_sum_us,
            pass: reallot_pass,
        },
        dashboard: FlowReport {
            flow: Flow::Dashboard,
            stats: dashboard_stats,
            pass: dashboard_pass,
        },
        reasons,
        pass,
    }
}

/// JSON string literal with RFC 8259 escapes.
fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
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

impl Report {
    /// `summary.json {unit, commit, image_digests[], pass, numbers{}}`;
    /// digests in input order; `numbers` holds [`REQUIRED_NUMBER_KEYS`].
    pub fn summary_json(&self) -> String {
        let (s, r, d) = (&self.save.stats, &self.reallot.stats, &self.dashboard.stats);
        let h = &self.reallot.hop_p95_us;
        let values: [u64; 21] = [
            s.n,
            s.p50_us,
            s.p95_us,
            s.p99_us,
            s.max_us,
            r.n,
            r.p50_us,
            r.p95_us,
            r.p99_us,
            r.max_us,
            h[0],
            h[1],
            h[2],
            h[3],
            h[4],
            self.reallot.hop_p95_sum_us,
            d.n,
            d.p50_us,
            d.p95_us,
            d.p99_us,
            d.max_us,
        ];
        let digests: Vec<String> = self.image_digests.iter().map(|x| json_str(x)).collect();
        let numbers: Vec<String> = REQUIRED_NUMBER_KEYS
            .iter()
            .zip(values)
            .map(|(k, v)| format!("    {}: {v}", json_str(k)))
            .collect();
        format!(
            "{{\n  \"unit\": {},\n  \"commit\": {},\n  \"image_digests\": [{}],\n  \"pass\": {},\n  \"numbers\": {{\n{}\n  }}\n}}\n",
            json_str(UNIT),
            json_str(&self.commit),
            digests.join(", "),
            self.pass,
            numbers.join(",\n"),
        )
    }
}

#[cfg(test)]
mod json;
#[cfg(test)]
mod live;
pub mod real_clock;
#[cfg(test)]
mod real_clock_tests;
pub mod reallot_db;
#[cfg(test)]
mod samples;
#[cfg(test)]
mod tests;
