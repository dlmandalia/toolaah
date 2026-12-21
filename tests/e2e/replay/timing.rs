//! Per-message timing record t0..t7 (03-hld-wa-path.md §2) and the
//! harness's own overhead clock.
//!
//! t0 = the stub's webhook send time (`POST /test/webhook` reply `t0`),
//! t7 = the stub's `received_at` of the bridge's first reply send. Both are
//! stub wall times (ISO-8601 UTC) in microseconds. t1..t6 are the hop stamps
//! M35 writes to `metric_latency`; that table has no message key, so the
//! harness fills them only when the caller links a row.
//!
//! CR-187 (D-667): the reply latency counts each millisecond once. While
//! core works on a claim (`IN_PROGRESS`, no t7 yet) the runner moves the
//! fake clock by the real time since its previous advance
//! ([`fake_step_ms`]), so the stub wall delta t7 - t0 and the fake advance
//! measure the same interval, and [`TimingRecord::reply_latency_ms`] is the
//! larger of the two, not their sum. A wait that only fake time ends (a core
//! timer, or a fixed step before t7) still raises the latency through `max`.

use std::time::Duration;

use toolaah_clock::{Clock, SystemClock};

/// Path classes with their NFR-1 `reply_deadline` in ms (03-hld-wa-path §1).
pub const DEADLINE_CODE_MS: u64 = 6_000;
pub const DEADLINE_CLOUD_MS: u64 = 8_000;
pub const DEADLINE_FILE_MS: u64 = 15_000;
/// NFR-1 hard maximum for any reply.
pub const MAX_REPLY_MS: u64 = 60_000;

/// Harness overhead budget per message (M36, 04-lld/02-w2-ops.md §6):
/// p50 / p99 / max.
pub const OVERHEAD_P50: Duration = Duration::from_millis(5);
pub const OVERHEAD_P99: Duration = Duration::from_millis(20);
pub const OVERHEAD_MAX: Duration = Duration::from_millis(50);
/// Full golden set on the fake clock (M36).
pub const FULL_SET_BUDGET: Duration = Duration::from_secs(5 * 60);

/// One replayed message.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TimingRecord {
    /// Golden case id (`GC-01a`...).
    pub case_id: String,
    /// The WA message id the harness sent (rewritten, unique per run).
    pub msg_id: String,
    /// t0..t7 in microseconds; index = hop point.
    pub t: [Option<i64>; 8],
    /// Fake-clock time the harness advanced core and bridge between t0 and
    /// the poll that first saw t7 (ms). CR-187 (D-667): while the claim is
    /// `IN_PROGRESS` this follows real time, so it measures the same
    /// interval as t7 - t0; the reply latency is the larger of the two.
    pub fake_advance_ms: u64,
    /// Real time spent in harness code, I/O and pauses excluded.
    pub overhead: Duration,
}

/// Where an unsettled message is when the runner advances the fake clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollPhase {
    /// No `msg_claim` row for the message yet.
    NoClaim,
    /// A claim is `IN_PROGRESS` and t7 has not been seen.
    InProgress,
    /// t7 has been seen; the claim has not settled.
    Replied,
}

/// Fake ms to advance on one unsettled poll (CR-187, D-667, option (c)).
///
/// - [`PollPhase::InProgress`]: the whole real ms in `real_since_last` (the
///   real time since the previous advance, read through [`Stopwatch`]).
///   Core is working on the message, possibly waiting on the real-time
///   provider, so the fake clock tracks real time 1:1. The caller carries
///   the sub-ms remainder.
/// - [`PollPhase::NoClaim`] and [`PollPhase::Replied`]: `step_ms`, so the
///   no-claim settle and the grace polls stay fast.
pub fn fake_step_ms(phase: PollPhase, real_since_last: Duration, step_ms: u64) -> u64 {
    match phase {
        PollPhase::InProgress => u64::try_from(real_since_last.as_millis()).unwrap_or(u64::MAX),
        PollPhase::NoClaim | PollPhase::Replied => step_ms,
    }
}

impl TimingRecord {
    /// Virtual reply latency t0 -> t7 in ms: the larger of the stub wall
    /// delta and the fake time advanced while waiting (CR-187, D-667: the
    /// fake clock follows real time while core works on the claim, so the
    /// two terms cover the same interval and a sum would count it twice).
    /// `None` without both points.
    pub fn reply_latency_ms(&self) -> Option<u64> {
        let (t0, t7) = (self.t[0]?, self.t[7]?);
        let wall = u64::try_from((t7 - t0).max(0) / 1_000).ok()?;
        Some(wall.max(self.fake_advance_ms))
    }

    /// Every present point is >= the previous present point.
    pub fn is_ordered(&self) -> bool {
        let present: Vec<i64> = self.t.iter().flatten().copied().collect();
        present.windows(2).all(|w| w[0] <= w[1])
    }
}

/// Real-time stopwatch for the harness itself. Real time is the point of
/// the overhead budget, so this is the one place the harness reads it, via
/// the sanctioned `toolaah-clock` source (clippy.toml time ban).
#[derive(Debug, Clone, Copy)]
pub struct Stopwatch {
    clock: SystemClock,
}

impl Default for Stopwatch {
    fn default() -> Self {
        Self::new()
    }
}

impl Stopwatch {
    pub fn new() -> Self {
        Self {
            clock: SystemClock::new(),
        }
    }

    /// Monotonic reading since the stopwatch started.
    pub fn now(&self) -> Duration {
        self.clock.monotonic().as_duration()
    }

    /// Wall time in microseconds since the epoch (for unique ids only).
    pub fn wall_micros(&self) -> i64 {
        self.clock.now_utc().unix_micros()
    }

    /// Runs `f`, adding its real duration to `excluded`.
    pub fn exclude<T>(&self, excluded: &mut Duration, f: impl FnOnce() -> T) -> T {
        let start = self.now();
        let out = f();
        *excluded += self.now().saturating_sub(start);
        out
    }
}

/// Nearest-rank percentile (`p` in 0..=100) of `values`; `None` if empty.
pub fn percentile<T: Copy + Ord>(values: &[T], p: u32) -> Option<T> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort();
    let p = p.min(100) as usize;
    let rank = (p * sorted.len()).div_ceil(100).max(1);
    sorted.get(rank - 1).copied()
}

/// Parses an ISO-8601 UTC instant (`2026-11-27T10:00:00.123Z`, fraction
/// optional, `Z` or `+00:00`) to microseconds since the epoch.
pub fn parse_iso_utc_micros(s: &str) -> Option<i64> {
    let s = s.trim();
    let body = s.strip_suffix('Z').or_else(|| s.strip_suffix("+00:00"))?;
    let (date, time) = body.split_once('T')?;
    let mut d = date.split('-');
    let year: i64 = d.next()?.parse().ok()?;
    let month: i64 = d.next()?.parse().ok()?;
    let day: i64 = d.next()?.parse().ok()?;
    if d.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (hms, frac) = match time.split_once('.') {
        Some((hms, frac)) => (hms, frac),
        None => (time, ""),
    };
    let mut t = hms.split(':');
    let hour: i64 = t.next()?.parse().ok()?;
    let min: i64 = t.next()?.parse().ok()?;
    let sec: i64 = t.next()?.parse().ok()?;
    if t.next().is_some() || hour > 23 || min > 59 || sec > 60 {
        return None;
    }
    if !frac.chars().all(|c| c.is_ascii_digit()) || frac.len() > 9 {
        return None;
    }
    let mut micros_frac: i64 = 0;
    for (i, c) in frac.chars().take(6).enumerate() {
        micros_frac += i64::from(c.to_digit(10)?) * 10_i64.pow(5 - i as u32);
    }
    let days = days_from_civil(year, month, day);
    Some(((days * 86_400 + hour * 3_600 + min * 60 + sec) * 1_000_000) + micros_frac)
}

/// H. Hinnant's days_from_civil.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}
