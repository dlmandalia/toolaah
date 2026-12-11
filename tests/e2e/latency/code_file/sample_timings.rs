//! Deterministic sample timings for the code and file paths (ADR-024:
//! suites run now on timings this unit defines; the PC-stack run replaces
//! this driver later).
//!
//! Each hop is drawn uniformly (whole µs) from a range inside its budget
//! (03-hld-wa-path §2). Code: AI hop 0, so t0 -> t7 <= 2,550 ms. File: the
//! t3 -> t4 hop is the document extract, 1.5..9 s, so t0 -> t7 < 15 s.

use super::super::lib::{LatencyPath, POINTS, Sample};
use super::driver::{DriveError, PathDriver};

/// Samples per path in a suite run (G7 minimum for p50/p95).
pub const SAMPLE_N: usize = 200;

/// Hop ranges in ms, inclusive.
const CODE_HOPS_MS: [(u64, u64); 7] = [
    (20, 100),
    (40, 200),
    (20, 100),
    (0, 0),
    (60, 300),
    (2, 50),
    (200, 1_800),
];
const FILE_HOPS_MS: [(u64, u64); 7] = [
    (20, 100),
    (40, 200),
    (20, 100),
    (1_500, 9_000),
    (60, 300),
    (2, 50),
    (200, 1_800),
];

/// Gap between consecutive messages' t0, µs.
const SPACING_US: i64 = 20_000_000;

/// Seeded driver for [`LatencyPath::Code`] and [`LatencyPath::File`].
#[derive(Debug, Clone)]
pub struct SampleTimings {
    state: u64,
}

impl SampleTimings {
    pub fn new(seed: u64) -> Self {
        // splitmix64 of the seed; xorshift needs a non-zero state.
        let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        Self { state: z.max(1) }
    }

    /// xorshift64*.
    fn next(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform µs in `lo_ms..=hi_ms` (in ms).
    fn draw_us(&mut self, (lo, hi): (u64, u64)) -> u64 {
        let span = (hi - lo) * 1_000 + 1;
        lo * 1_000 + self.next() % span
    }
}

impl PathDriver for SampleTimings {
    fn drive(&mut self, path: LatencyPath, seq: usize) -> Result<Sample, DriveError> {
        let ranges = match path {
            LatencyPath::Code => &CODE_HOPS_MS,
            LatencyPath::File => &FILE_HOPS_MS,
            other => return Err(DriveError::Unsupported(other)),
        };
        let seq_i = i64::try_from(seq).unwrap_or(i64::MAX / SPACING_US);
        let mut t = 1_000_000 + seq_i.saturating_mul(SPACING_US);
        let mut s = Sample::new(path, format!("{}-{seq:05}", path.as_str())).with_point(0, t);
        for (point, range) in (1..POINTS).zip(ranges) {
            t = t.saturating_add(i64::try_from(self.draw_us(*range)).unwrap_or(i64::MAX));
            s = s.with_point(point, t);
        }
        s.outcome = "ok".into();
        Ok(s)
    }
}

/// A sample whose hops are `hops_ms`, starting at t0 = `t0_us`.
pub fn sample_from_hops(path: LatencyPath, msg_id: &str, t0_us: i64, hops_ms: [u64; 7]) -> Sample {
    let mut t = t0_us;
    let mut s = Sample::new(path, msg_id).with_point(0, t);
    for (point, ms) in (1..POINTS).zip(hops_ms) {
        t = t.saturating_add(i64::try_from(ms.saturating_mul(1_000)).unwrap_or(i64::MAX));
        s = s.with_point(point, t);
    }
    s
}
