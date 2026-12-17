//! M36 U3.02b latency suite, AI paths: cloud and local (04-lld/03-w3.md §3,
//! §5; 03-hld-wa-path.md §1-2; 03-hld-channels.md §2). Holdout-writer only
//! (03-w3 §1.2; Lakshmana ruling on issue #167: self-contained, sample
//! timings only, no calls to real cloud or local models).
//!
//! Contract: the per-message clock stamps t0..t7 and the logged AI attempts
//! of one run go in; per-path p50/p95/max, per-hop p95, the asked count, the
//! run wall time, the peak permit use and a sorted list of rule violations
//! come out, and `summary.json {unit, commit, image_digests[], pass,
//! numbers{}}` (03-w3 §1.3) is rendered from that.
//!
//! Rules (the tests in `tests.rs` pin each one):
//! - Path comes from the attempts, never from a label. The answering
//!   attempt is the one with [`Outcome::Ok`]. If its chain step is local the
//!   message is on the local path, else on the cloud path. No `Ok` attempt
//!   means the chain was exhausted and the group was asked: counted in
//!   `asked`, in neither path.
//! - Latency of a message = `t[7] - t[0]` (reply latency, wa-path §1).
//!   Hop k (1..=7) = `t[k] - t[k-1]`; hop 4 (t3 -> t4) is the AI hop.
//! - Percentiles are nearest rank: rank = ceil(pct * n / 100), min 1, over
//!   the sorted values. `n == 0` gives 0 for every statistic.
//! - Gates (inclusive unless noted): n >= [`MIN_N`] on each path; cloud
//!   p95 <= [`CLOUD_P95_MS`]; local p95 <= [`LOCAL_P95_MS`] (the 8 s cloud
//!   window + the 12 s Qwen step, NFR-1 / FR-120); every message, asked
//!   ones included, < [`MAX_REPLY_MS`] (strict); wall time (min t0 to max
//!   t7) <= [`WALL_CAP_MS`] (03-w3 §5).
//! - Sample checks. A sample is malformed, reported and left out of every
//!   statistic, the wall time and the permit count, when: its stamps are
//!   not non-decreasing ([`Violation::NonMonotonic`]); its `msg_id` was
//!   already seen (every later copy is [`Violation::DuplicateMsg`]); an
//!   attempt names a provider not in the chain
//!   ([`Violation::UnknownProvider`]); or its attempts are bad
//!   ([`Violation::BadAttempts`]: none at all, `end < start`, outside
//!   `[t3, t4]`, overlapping or out of time order, more than one `Ok`, or an
//!   `Ok` that is not the last attempt).
//! - FR-13: attempts follow the configured chain (Settings order): the
//!   chain index of each attempt is strictly greater than the one before,
//!   gaps allowed. Otherwise [`Violation::ChainOrder`].
//! - FR-120: every cloud attempt ends by `t3 + AI_WINDOW_MS` (one shared
//!   window for all cloud steps; [`Violation::CloudWindow`]). Every attempt
//!   lasts at most its step's `cap_ms` ([`Violation::StepCap`]). A capped
//!   cloud attempt whose chain has an uncapped ("rest") cloud step later
//!   must also end by `t3 + AI_WINDOW_MS - REST_RESERVE_MS`, so the rest
//!   step keeps >= 1.0 s ([`Violation::StepCap`] too).
//! - Permits (ai-adapter N1): attempts that are not `Skipped` or `Busy`
//!   hold a permit over the half-open interval `[start, end)`. Peak
//!   concurrent cloud holders <= [`CLOUD_PERMITS`], local <=
//!   [`LOCAL_PERMITS`].
//! - Messages failing ChainOrder, StepCap, CloudWindow or OverMaxReply are
//!   real measurements: they stay in the statistics.
//! - `violations` is sorted ([`Violation`] derives `Ord`) and deduplicated,
//!   so the report does not depend on input order. `pass` is true only when
//!   it is empty.
//! - `summary_json` refuses a commit that is not 40 lowercase hex, an empty
//!   digest list, or a digest that is not `sha256:` + 64 lowercase hex.
//!
//! `w2w3` (CR-174, D-654) is the W2/W3 mock evidence under Indrajit's G7
//! deferral of 17-12, not the real-clock U3.02b run: W2 measures our own
//! `/v1/extract` overhead against the U3.01 `mock` provider (n >= 200,
//! p50/p99, provider time excluded), and W3 drives a 30 s and a hanging mock
//! provider (timeout in budget, probes stay responsive, no leak over 200
//! runs). It writes `w2w3-summary.json`, never `summary.json`, so the
//! real-clock gate `U3_02b_evidence_summary_json_complete` stays red until
//! the W4 run.
#![allow(dead_code)]

/// Unit id written into `summary.json`.
pub const UNIT: &str = "U3.02b";

/// Samples needed on each path (03-w3 §3; G7 method F16).
pub const MIN_N: u64 = 200;
/// Cloud path p95 gate, ms (NFR-1; 03-w3 §3).
pub const CLOUD_P95_MS: u64 = 8_000;
/// Local Qwen step, ms (FR-120).
pub const LOCAL_STEP_MS: u64 = 12_000;
/// Local path p95 gate, ms: the 8 s window + the 12 s Qwen step.
pub const LOCAL_P95_MS: u64 = CLOUD_P95_MS + LOCAL_STEP_MS;
/// Every reply must be strictly under this, ms (NFR-1 max < 60 s).
pub const MAX_REPLY_MS: u64 = 60_000;
/// Shared AI window for all cloud steps after the hops, ms (wa-path §1).
pub const AI_WINDOW_MS: u64 = 5_450;
/// Time the uncapped "rest" cloud step always keeps, ms (Indrajit N1).
pub const REST_RESERVE_MS: u64 = 1_000;
/// Cloud-AI hop budgets t0->t1 .. t6->t7, ms (wa-path §2). Sum = 8,000.
pub const HOP_BUDGET_MS: [u64; 7] = [100, 200, 100, 5_450, 300, 50, 1_800];
/// Concurrent cloud provider calls (ai-adapter N1).
pub const CLOUD_PERMITS: u32 = 2;
/// Concurrent local Qwen calls (ai-adapter N1).
pub const LOCAL_PERMITS: u32 = 1;
/// Run wall-time cap incl. harness, ms (03-w3 §5: 1 h).
pub const WALL_CAP_MS: u64 = 3_600_000;

/// Keys of `numbers{}` in `summary.json`; every value is a JSON integer.
pub const NUMBER_KEYS: [&str; 13] = [
    "cloud_n",
    "cloud_p50_ms",
    "cloud_p95_ms",
    "cloud_max_ms",
    "local_n",
    "local_p50_ms",
    "local_p95_ms",
    "local_max_ms",
    "asked",
    "wall_ms",
    "max_cloud_permits",
    "max_local_permits",
    "violations",
];

/// One step of a job's AI chain (Settings `ai.chain.<job>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainStep {
    pub provider: &'static str,
    /// `true` for the local Qwen step.
    pub local: bool,
    /// Step cap, ms; `None` = the cloud "rest" step (whatever window is left).
    pub cap_ms: Option<u64>,
}

/// Default chain (FR-13 order; 03-hld-channels §2; caps wa-path §1).
pub const DEFAULT_CHAIN: [ChainStep; 4] = [
    ChainStep {
        provider: "codex_cli",
        local: false,
        cap_ms: Some(3_000),
    },
    ChainStep {
        provider: "claude_cli",
        local: false,
        cap_ms: Some(1_500),
    },
    ChainStep {
        provider: "openai_api",
        local: false,
        cap_ms: None,
    },
    ChainStep {
        provider: "qwen_local",
        local: true,
        cap_ms: Some(LOCAL_STEP_MS),
    },
];

/// Outcome of one logged attempt (03-hld-channels §2 `attempts[].outcome`,
/// plus `Busy` for the permit fail-fast).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Outcome {
    Ok,
    Timeout,
    Limit,
    Error,
    Invalid,
    Skipped,
    Busy,
}

/// One logged AI attempt; times on the same clock as the sample's stamps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attempt {
    pub provider: String,
    pub outcome: Outcome,
    pub start_ms: u64,
    pub end_ms: u64,
}

/// One measured message: clock points t0..t7 (ms) and its attempts in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sample {
    pub msg_id: String,
    pub t: [u64; 8],
    pub attempts: Vec<Attempt>,
}

/// Everything one run hands to the suite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunInput {
    pub chain: Vec<ChainStep>,
    pub samples: Vec<Sample>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Path {
    Cloud,
    Local,
}

/// Statistics of one path; all 0 when `n == 0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PathStats {
    pub n: u64,
    pub p50_ms: u64,
    pub p95_ms: u64,
    pub max_ms: u64,
    /// Nearest-rank p95 of each hop t0->t1 .. t6->t7, independently.
    pub hop_p95_ms: [u64; 7],
}

/// One broken rule.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Violation {
    TooFewSamples { path: Path, n: u64 },
    P95OverGate { path: Path, p95_ms: u64 },
    OverMaxReply { msg_id: String, ms: u64 },
    NonMonotonic { msg_id: String },
    DuplicateMsg { msg_id: String },
    UnknownProvider { msg_id: String, provider: String },
    BadAttempts { msg_id: String },
    ChainOrder { msg_id: String },
    StepCap { msg_id: String, provider: String },
    CloudWindow { msg_id: String },
    CloudPermits { max: u32 },
    LocalPermits { max: u32 },
    WallTime { ms: u64 },
}

/// Result of one run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub cloud: PathStats,
    pub local: PathStats,
    pub asked: u64,
    pub wall_ms: u64,
    pub max_cloud_permits: u32,
    pub max_local_permits: u32,
    pub violations: Vec<Violation>,
    pub pass: bool,
}

/// Why `summary_json` refused to render.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SummaryError {
    BadCommit,
    NoDigests,
    BadDigest(String),
}

/// Nearest-rank percentile of `sorted`; 0 when empty.
fn nearest_rank(sorted: &[u64], pct: u64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let n = sorted.len() as u64;
    let rank = (pct * n).div_ceil(100).max(1);
    sorted[(rank - 1) as usize]
}

fn path_stats(samples: &[&Sample]) -> PathStats {
    let mut lat: Vec<u64> = samples.iter().map(|s| s.t[7] - s.t[0]).collect();
    lat.sort_unstable();
    let mut hop_p95_ms = [0; 7];
    for (k, slot) in hop_p95_ms.iter_mut().enumerate() {
        let mut hop: Vec<u64> = samples.iter().map(|s| s.t[k + 1] - s.t[k]).collect();
        hop.sort_unstable();
        *slot = nearest_rank(&hop, 95);
    }
    PathStats {
        n: lat.len() as u64,
        p50_ms: nearest_rank(&lat, 50),
        p95_ms: nearest_rank(&lat, 95),
        max_ms: lat.last().copied().unwrap_or(0),
        hop_p95_ms,
    }
}

/// Peak number of half-open `[start, end)` intervals held at once.
fn peak(intervals: &[(u64, u64)]) -> u32 {
    // At equal times an end (0) sorts before a start (1): touching is free.
    let mut events: Vec<(u64, u8)> = Vec::new();
    for &(s, e) in intervals.iter().filter(|(s, e)| s < e) {
        events.push((s, 1));
        events.push((e, 0));
    }
    events.sort_unstable();
    let (mut cur, mut max) = (0u32, 0u32);
    for (_, kind) in events {
        if kind == 1 {
            cur += 1;
            max = max.max(cur);
        } else {
            cur -= 1;
        }
    }
    max
}

/// Malformed-sample checks; returns the violations found (empty = usable).
fn malformed(s: &Sample, chain: &[ChainStep]) -> Vec<Violation> {
    let id = || s.msg_id.clone();
    let mut out = Vec::new();
    if s.t.windows(2).any(|w| w[1] < w[0]) {
        out.push(Violation::NonMonotonic { msg_id: id() });
    }
    for a in &s.attempts {
        if !chain.iter().any(|c| c.provider == a.provider) {
            out.push(Violation::UnknownProvider {
                msg_id: id(),
                provider: a.provider.clone(),
            });
        }
    }
    let oks = s.attempts.iter().filter(|a| a.outcome == Outcome::Ok).count();
    let ok_not_last = s.attempts.iter().rev().skip(1).any(|a| a.outcome == Outcome::Ok);
    let bad = s.attempts.is_empty()
        || oks > 1
        || ok_not_last
        || s.attempts
            .iter()
            .any(|a| a.end_ms < a.start_ms || a.start_ms < s.t[3] || a.end_ms > s.t[4])
        || s.attempts.windows(2).any(|w| w[1].start_ms < w[0].end_ms);
    if bad {
        out.push(Violation::BadAttempts { msg_id: id() });
    }
    out
}

/// Applies every rule above to one run.
pub fn evaluate(input: &RunInput) -> Report {
    let chain = &input.chain;
    let step = |p: &str| chain.iter().position(|c| c.provider == p);

    // A fixed order makes "first copy" of a duplicate, and so the whole
    // report, independent of the input order.
    let mut samples: Vec<&Sample> = input.samples.iter().collect();
    samples.sort_by(|a, b| {
        let key = |s: &Sample| {
            let att: Vec<(String, Outcome, u64, u64)> = s
                .attempts
                .iter()
                .map(|a| (a.provider.clone(), a.outcome, a.start_ms, a.end_ms))
                .collect();
            (s.msg_id.clone(), s.t, att)
        };
        key(a).cmp(&key(b))
    });

    let mut violations = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut cloud = Vec::new();
    let mut local = Vec::new();
    let mut asked = 0u64;
    let mut wall: Option<(u64, u64)> = None;
    let mut cloud_holds = Vec::new();
    let mut local_holds = Vec::new();

    for s in samples {
        if !seen.insert(s.msg_id.as_str()) {
            violations.push(Violation::DuplicateMsg {
                msg_id: s.msg_id.clone(),
            });
            continue;
        }
        let bad = malformed(s, chain);
        if !bad.is_empty() {
            violations.extend(bad);
            continue;
        }

        let id = || s.msg_id.clone();
        let t3 = s.t[3];
        let window_end = t3 + AI_WINDOW_MS;
        let steps: Vec<usize> = s.attempts.iter().filter_map(|a| step(&a.provider)).collect();
        if steps.windows(2).any(|w| w[1] <= w[0]) {
            violations.push(Violation::ChainOrder { msg_id: id() });
        }
        for (a, &k) in s.attempts.iter().zip(&steps) {
            let c = &chain[k];
            let rest_later = chain[k + 1..].iter().any(|r| !r.local && r.cap_ms.is_none());
            let over_cap = c.cap_ms.is_some_and(|cap| a.end_ms - a.start_ms > cap);
            let into_reserve =
                !c.local && c.cap_ms.is_some() && rest_later && a.end_ms > window_end - REST_RESERVE_MS;
            if over_cap || into_reserve {
                violations.push(Violation::StepCap {
                    msg_id: id(),
                    provider: a.provider.clone(),
                });
            }
            if !c.local && a.end_ms > window_end {
                violations.push(Violation::CloudWindow { msg_id: id() });
            }
            if !matches!(a.outcome, Outcome::Skipped | Outcome::Busy) {
                let holds = if c.local { &mut local_holds } else { &mut cloud_holds };
                holds.push((a.start_ms, a.end_ms));
            }
        }

        let latency = s.t[7] - s.t[0];
        if latency >= MAX_REPLY_MS {
            violations.push(Violation::OverMaxReply {
                msg_id: id(),
                ms: latency,
            });
        }
        wall = Some(match wall {
            None => (s.t[0], s.t[7]),
            Some((lo, hi)) => (lo.min(s.t[0]), hi.max(s.t[7])),
        });
        let answered = s.attempts.iter().zip(&steps).find(|(a, _)| a.outcome == Outcome::Ok);
        match answered {
            None => asked += 1,
            Some((_, &k)) if chain[k].local => local.push(s),
            Some(_) => cloud.push(s),
        }
    }

    let cloud = path_stats(&cloud);
    let local = path_stats(&local);
    for (path, stats, gate) in [(Path::Cloud, &cloud, CLOUD_P95_MS), (Path::Local, &local, LOCAL_P95_MS)] {
        if stats.n < MIN_N {
            violations.push(Violation::TooFewSamples { path, n: stats.n });
        }
        if stats.p95_ms > gate {
            violations.push(Violation::P95OverGate {
                path,
                p95_ms: stats.p95_ms,
            });
        }
    }
    let wall_ms = wall.map_or(0, |(lo, hi)| hi - lo);
    if wall_ms > WALL_CAP_MS {
        violations.push(Violation::WallTime { ms: wall_ms });
    }
    let max_cloud_permits = peak(&cloud_holds);
    let max_local_permits = peak(&local_holds);
    if max_cloud_permits > CLOUD_PERMITS {
        violations.push(Violation::CloudPermits { max: max_cloud_permits });
    }
    if max_local_permits > LOCAL_PERMITS {
        violations.push(Violation::LocalPermits { max: max_local_permits });
    }

    violations.sort();
    violations.dedup();
    let pass = violations.is_empty();
    Report {
        cloud,
        local,
        asked,
        wall_ms,
        max_cloud_permits,
        max_local_permits,
        violations,
        pass,
    }
}

fn is_lower_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl Report {
    /// `summary.json` text: `unit` = [`UNIT`], `commit`, `image_digests`,
    /// `pass`, and `numbers` with exactly [`NUMBER_KEYS`]
    /// (`violations` = `self.violations.len()`).
    pub fn summary_json(&self, commit: &str, image_digests: &[String]) -> Result<String, SummaryError> {
        if !is_lower_hex(commit, 40) {
            return Err(SummaryError::BadCommit);
        }
        if image_digests.is_empty() {
            return Err(SummaryError::NoDigests);
        }
        for d in image_digests {
            if !d.strip_prefix("sha256:").is_some_and(|h| is_lower_hex(h, 64)) {
                return Err(SummaryError::BadDigest(d.clone()));
            }
        }
        let values = [
            self.cloud.n,
            self.cloud.p50_ms,
            self.cloud.p95_ms,
            self.cloud.max_ms,
            self.local.n,
            self.local.p50_ms,
            self.local.p95_ms,
            self.local.max_ms,
            self.asked,
            self.wall_ms,
            u64::from(self.max_cloud_permits),
            u64::from(self.max_local_permits),
            self.violations.len() as u64,
        ];
        let numbers: serde_json::Map<String, serde_json::Value> = NUMBER_KEYS
            .iter()
            .zip(values)
            .map(|(k, v)| ((*k).to_string(), v.into()))
            .collect();
        let doc = serde_json::json!({
            "unit": UNIT,
            "commit": commit,
            "image_digests": image_digests,
            "pass": self.pass,
            "numbers": numbers,
        });
        Ok(format!("{doc:#}\n"))
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod w2w3;
