//! Per-path collector shared by the suites and the replay / UI flows.

use std::collections::BTreeMap;

use super::gate::{GateReport, evaluate_latencies, gate_for};
use super::hops::HopHistograms;
use super::path::LatencyPath;
use super::sample::Sample;

/// Collects samples and spans per path.
#[derive(Debug, Clone, Default)]
pub struct Recorder {
    latencies: BTreeMap<LatencyPath, Vec<u64>>,
    incomplete: BTreeMap<LatencyPath, usize>,
    wrong_path: BTreeMap<LatencyPath, usize>,
    samples: BTreeMap<LatencyPath, Vec<Sample>>,
}

impl Recorder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a WA sample under its own path; a sample with no usable
    /// t0 -> t7 counts as incomplete.
    pub fn record_sample(&mut self, sample: Sample) {
        let path = sample.path;
        match sample.e2e_us() {
            Ok(us) => self.latencies.entry(path).or_default().push(us),
            Err(_) => self.record_incomplete(path),
        }
        self.samples.entry(path).or_default().push(sample);
    }

    /// Records one span (UI save, re-allot, dashboard, replay step) in µs.
    /// `end < start` counts as incomplete.
    pub fn record_span(&mut self, path: LatencyPath, start_us: i64, end_us: i64) {
        match u64::try_from(i128::from(end_us) - i128::from(start_us)) {
            Ok(us) => self.latencies.entry(path).or_default().push(us),
            Err(_) => self.record_incomplete(path),
        }
    }

    /// Records a message that never finished (timeout).
    pub fn record_incomplete(&mut self, path: LatencyPath) {
        *self.incomplete.entry(path).or_default() += 1;
    }

    /// Records a sample that came back under another path than the one
    /// asked for; it is counted against `asked` and not measured.
    pub fn record_wrong_path(&mut self, asked: LatencyPath) {
        *self.wrong_path.entry(asked).or_default() += 1;
    }

    /// Gate report for `path` with [`gate_for`].
    pub fn report(&self, path: LatencyPath) -> GateReport {
        let lat = self.latencies.get(&path).map_or(&[][..], Vec::as_slice);
        let incomplete = self.incomplete.get(&path).copied().unwrap_or(0);
        let wrong_path = self.wrong_path.get(&path).copied().unwrap_or(0);
        evaluate_latencies(&gate_for(path), lat, incomplete, wrong_path)
    }

    /// Per-hop histograms of the samples recorded for `path`.
    pub fn hops(&self, path: LatencyPath) -> HopHistograms {
        HopHistograms::from_samples(self.samples.get(&path).into_iter().flatten())
    }
}
