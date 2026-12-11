//! Nearest-rank percentiles (00-bench-hooks §2) over microsecond values.

/// p50 and p95 need at least this many samples (G7 method).
pub const MIN_N_P95: usize = 200;
/// p99 below this many samples is labelled indicative (G7 method).
pub const MIN_N_P99: usize = 1_000;

/// Nearest-rank percentile of an ascending slice; `per_mille` is 0..=1000
/// (950 = p95, 999 = p99.9). `None` when empty.
pub fn nearest_rank(sorted: &[u64], per_mille: u32) -> Option<u64> {
    if sorted.is_empty() {
        return None;
    }
    let p = per_mille.min(1_000) as usize;
    let rank = (p * sorted.len()).div_ceil(1_000).max(1);
    sorted.get(rank - 1).copied()
}

/// Microseconds to whole milliseconds, rounded up (a gate never passes on
/// a rounded-down number).
pub fn ms_ceil(us: u64) -> u64 {
    us.div_ceil(1_000)
}

/// Sorted latency values in microseconds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Histogram {
    sorted: Vec<u64>,
}

impl Histogram {
    pub fn from_us(values: impl IntoIterator<Item = u64>) -> Self {
        let mut sorted: Vec<u64> = values.into_iter().collect();
        sorted.sort_unstable();
        Self { sorted }
    }
    pub fn n(&self) -> usize {
        self.sorted.len()
    }
    pub fn is_empty(&self) -> bool {
        self.sorted.is_empty()
    }
    pub fn percentile(&self, per_mille: u32) -> Option<u64> {
        nearest_rank(&self.sorted, per_mille)
    }
    pub fn p50(&self) -> Option<u64> {
        self.percentile(500)
    }
    pub fn p95(&self) -> Option<u64> {
        self.percentile(950)
    }
    pub fn p99(&self) -> Option<u64> {
        self.percentile(990)
    }
    pub fn min(&self) -> Option<u64> {
        self.sorted.first().copied()
    }
    pub fn max(&self) -> Option<u64> {
        self.sorted.last().copied()
    }
    /// True while n < [`MIN_N_P99`].
    pub fn p99_indicative(&self) -> bool {
        self.n() < MIN_N_P99
    }
    pub fn values(&self) -> &[u64] {
        &self.sorted
    }
}
