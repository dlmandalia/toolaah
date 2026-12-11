//! Per-message timing record t0..t7 (03-hld-wa-path.md §2) and the
//! harness's own overhead clock.
//!
//! t0 = the stub's webhook send time (`POST /test/webhook` reply `t0`),
//! t7 = the stub's `received_at` of the bridge's first reply send. Both are
//! stub wall times (ISO-8601 UTC) in microseconds. t1..t6 are the hop stamps
//! M35 writes to `metric_latency`; that table has no message key, so the
//! harness fills them only when the caller links a row.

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
    /// Fake-clock time the harness advanced between t0 and the poll that
    /// first saw t7 (ms). Added to t7 - t0 for the virtual reply latency.
    pub fake_advance_ms: u64,
    /// Real time spent in harness code, I/O and pauses excluded.
    pub overhead: Duration,
}

impl TimingRecord {
    /// Virtual reply latency t0 -> t7 in ms: stub wall delta plus the fake
    /// time advanced while waiting. `None` without both points.
    pub fn reply_latency_ms(&self) -> Option<u64> {
        let (t0, t7) = (self.t[0]?, self.t[7]?);
        let wall = u64::try_from((t7 - t0).max(0) / 1_000).ok()?;
        Some(wall + self.fake_advance_ms)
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
