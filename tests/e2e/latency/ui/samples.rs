//! Sample timings this unit defines (ADR-024 ruling on #168: suites are
//! written now against sample timings; the real PC-stack run comes later).
//!
//! Each set has exactly [`N`] = 200 samples whose nearest-rank percentiles
//! equal the LLD targets (walkthrough §4, p50 / p95 / p99 / p99.9 as max):
//! rank 100 = p50, rank 190 = p95, rank 198 = p99, rank 200 = max. Values
//! between anchors are linear. Sets are scattered (not sorted) so the code
//! under test has to sort.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::ReallotPoints;

pub const N: usize = 200;

/// Coprime with 200, so `i * SCATTER % N` is a permutation.
const SCATTER: usize = 73;

/// (1-based rank, value) anchors; first rank 1, last rank `N`.
pub type Anchors = [(usize, u64); 5];

/// UI save, µs: p50 80, p95 240, p99 300, max 800 ms (p99.9 target).
pub const SAVE: Anchors = [
    (1, 30_000),
    (100, 80_000),
    (190, 240_000),
    (198, 300_000),
    (200, 800_000),
];

/// Dashboard, µs: p50 300 ms, p95 1 s, p99 1.5 s, max 2.5 s.
pub const DASHBOARD: Anchors = [
    (1, 100_000),
    (100, 300_000),
    (190, 1_000_000),
    (198, 1_500_000),
    (200, 2_500_000),
];

/// Re-allot hops, µs, in `HOPS` order. Per-rank sums: p50 200 ms,
/// p95 50+50+300+250+30 = 680 ms, p99 1.3 s, max 2 s.
pub const REALLOT_HOPS: [Anchors; 5] = [
    [
        (1, 1_000),
        (100, 10_000),
        (190, 50_000),
        (198, 100_000),
        (200, 150_000),
    ],
    [
        (1, 2_000),
        (100, 15_000),
        (190, 50_000),
        (198, 100_000),
        (200, 150_000),
    ],
    [
        (1, 20_000),
        (100, 100_000),
        (190, 300_000),
        (198, 600_000),
        (200, 1_000_000),
    ],
    [
        (1, 10_000),
        (100, 70_000),
        (190, 250_000),
        (198, 450_000),
        (200, 500_000),
    ],
    [
        (1, 1_000),
        (100, 5_000),
        (190, 30_000),
        (198, 50_000),
        (200, 200_000),
    ],
];

/// `N` values, sorted ascending, linear between anchors.
pub fn ladder(anchors: &Anchors) -> Vec<u64> {
    assert_eq!(anchors[0].0, 1);
    assert_eq!(anchors[anchors.len() - 1].0, N);
    let mut out = Vec::with_capacity(N);
    for rank in 1..=N {
        let seg = anchors.windows(2).find(|w| rank <= w[1].0).unwrap();
        let ((r0, v0), (r1, v1)) = (seg[0], seg[1]);
        let v = if rank <= r0 {
            v0
        } else {
            v0 + (v1 - v0) * (rank - r0) as u64 / (r1 - r0) as u64
        };
        out.push(v);
    }
    assert!(out.windows(2).all(|w| w[0] <= w[1]));
    out
}

/// A fixed permutation of `sorted`.
pub fn scatter<T: Copy>(sorted: &[T]) -> Vec<T> {
    assert_eq!(sorted.len(), N);
    (0..N).map(|i| sorted[i * SCATTER % N]).collect()
}

/// Scattered sample set for one anchor table.
pub fn set(anchors: &Anchors) -> Vec<u64> {
    scatter(&ladder(anchors))
}

/// Clock points for per-sample hops (`HOPS` order). Sample i starts at
/// t_commit = 1 s + i x 5 s so samples never share a point.
pub fn points(hops: &[[u64; 5]]) -> Vec<ReallotPoints> {
    hops.iter()
        .enumerate()
        .map(|(i, h)| {
            let t_commit_us = 1_000_000 + i as u64 * 5_000_000;
            let t_pickup_us = t_commit_us + h[0];
            let t_solve0_us = t_pickup_us + h[1];
            let t_solve1_us = t_solve0_us + h[2];
            let t_alloc_commit_us = t_solve1_us + h[3];
            ReallotPoints {
                t_commit_us,
                t_pickup_us,
                t_solve0_us,
                t_solve1_us,
                t_alloc_commit_us,
                t_visible_us: t_alloc_commit_us + h[4],
            }
        })
        .collect()
}

/// Nominal re-allot run: hops rise together (rank r of every hop in one
/// sample), so the end-to-end p95 equals the hop sum, 680 ms.
pub fn reallot_nominal() -> Vec<ReallotPoints> {
    let ladders: Vec<Vec<u64>> = REALLOT_HOPS.iter().map(ladder).collect();
    let rows: Vec<[u64; 5]> = (0..N)
        .map(|r| {
            [
                ladders[0][r],
                ladders[1][r],
                ladders[2][r],
                ladders[3][r],
                ladders[4][r],
            ]
        })
        .collect();
    scatter(&points(&rows))
}

/// `N` copies of one hop row.
pub fn reallot_constant(hops: [u64; 5]) -> Vec<ReallotPoints> {
    points(&vec![hops; N])
}
