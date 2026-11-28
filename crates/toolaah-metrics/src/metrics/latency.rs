//! Pure latency helpers for NFR-1 (reply) and NFR-2 (save, re-allot), plus a nearest-rank p95.

use toolaah_ports::LatencyRow;

/// Reply latency `t7 - t0` (NFR-1), in the stamps' unit.
pub fn reply_latency(row: &LatencyRow) -> Option<i64> {
    span(row.t0, row.t7)
}

/// Save latency `t_commit - t2` (NFR-2), in the stamps' unit.
pub fn save_latency(row: &LatencyRow) -> Option<i64> {
    span(row.t2, row.t_commit)
}

/// Re-allot latency `t_visible - t_commit` (NFR-2), in the stamps' unit.
pub fn reallot_latency(row: &LatencyRow) -> Option<i64> {
    span(row.t_commit, row.t_visible)
}

/// `end - start`; `None` when a stamp is missing, the subtraction overflows or the result is
/// negative.
fn span(start: Option<i64>, end: Option<i64>) -> Option<i64> {
    end?.checked_sub(start?).filter(|d| *d >= 0)
}

/// Nearest-rank p95: the value at 1-based rank `ceil(95 * n / 100)` of the sorted durations.
/// `None` for an empty slice.
pub fn p95(durations: &[i64]) -> Option<i64> {
    let rank = durations
        .len()
        .checked_mul(95)?
        .checked_add(99)?
        .checked_div(100)?;
    let mut sorted = durations.to_vec();
    sorted.sort_unstable();
    sorted.get(rank.checked_sub(1)?).copied()
}
