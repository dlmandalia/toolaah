//! Per-hop histograms and budgets (03-hld-wa-path §2 table).

use super::sample::Sample;
use super::stats::Histogram;

/// Hops between the eight clock points.
pub const HOPS: usize = 7;
pub const HOP_NAMES: [&str; HOPS] = ["t0-t1", "t1-t2", "t2-t3", "t3-t4", "t4-t5", "t5-t6", "t6-t7"];
/// Cloud-AI hop budgets, ms (sum 8,000).
pub const CLOUD_HOP_BUDGET_MS: [u64; HOPS] = [100, 200, 100, 5_450, 300, 50, 1_800];
/// Code path: AI hop 0 (sum 2,550).
pub const CODE_HOP_BUDGET_MS: [u64; HOPS] = [100, 200, 100, 0, 300, 50, 1_800];

/// One histogram per hop, plus how many samples each hop skipped.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HopHistograms {
    pub hops: [Histogram; HOPS],
    /// Samples with a missing stamp or a negative delta for that hop.
    pub skipped: [usize; HOPS],
}

impl HopHistograms {
    pub fn from_samples<'a>(samples: impl IntoIterator<Item = &'a Sample>) -> Self {
        let mut values: [Vec<u64>; HOPS] = Default::default();
        let mut skipped = [0usize; HOPS];
        for s in samples {
            for (hop, (vals, skip)) in values.iter_mut().zip(skipped.iter_mut()).enumerate() {
                match s.hop_us(hop) {
                    Some(us) => vals.push(us),
                    None => *skip += 1,
                }
            }
        }
        Self {
            hops: values.map(Histogram::from_us),
            skipped,
        }
    }
}

/// Sum of a hop budget row, ms.
pub fn budget_sum(budget: &[u64; HOPS]) -> u64 {
    budget.iter().sum()
}
