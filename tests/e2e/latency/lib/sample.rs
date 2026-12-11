//! One message's clock points t0..t7 (03-hld-wa-path §2; sql/0013
//! `metric_latency`), monotonic microseconds.

use std::fmt;

use super::path::LatencyPath;

/// Clock points t0..t7.
pub const POINTS: usize = 8;

/// One measured message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sample {
    pub path: LatencyPath,
    pub msg_id: String,
    /// t0..t7 in microseconds; index = clock point.
    pub t: [Option<i64>; POINTS],
    /// `metric_latency.outcome`.
    pub outcome: String,
}

/// Why a sample has no end-to-end latency.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleError {
    MissingT0,
    /// No reply seen (timeout); counts as incomplete, never dropped.
    MissingT7,
    /// t7 earlier than t0 on the bridge clock.
    Backwards { t0: i64, t7: i64 },
}

impl fmt::Display for SampleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingT0 => f.write_str("t0 missing"),
            Self::MissingT7 => f.write_str("t7 missing (no reply)"),
            Self::Backwards { t0, t7 } => write!(f, "t7 {t7} before t0 {t0}"),
        }
    }
}

impl std::error::Error for SampleError {}

impl Sample {
    pub fn new(path: LatencyPath, msg_id: impl Into<String>) -> Self {
        Self {
            path,
            msg_id: msg_id.into(),
            t: [None; POINTS],
            outcome: String::new(),
        }
    }

    /// Sets clock point `point` (0..=7); larger indexes are ignored.
    pub fn with_point(mut self, point: usize, us: i64) -> Self {
        if let Some(slot) = self.t.get_mut(point) {
            *slot = Some(us);
        }
        self
    }

    /// Reply latency t0 -> t7 in microseconds.
    pub fn e2e_us(&self) -> Result<u64, SampleError> {
        let t0 = self.t[0].ok_or(SampleError::MissingT0)?;
        let t7 = self.t[POINTS - 1].ok_or(SampleError::MissingT7)?;
        u64::try_from(i128::from(t7) - i128::from(t0)).map_err(|_| SampleError::Backwards { t0, t7 })
    }

    /// Hop `hop` (0..7) = t[hop+1] - t[hop]; `None` when a stamp is missing,
    /// the delta is negative (per-host clocks) or `hop` is out of range.
    pub fn hop_us(&self, hop: usize) -> Option<u64> {
        let start = (*self.t.get(hop)?)?;
        let end = (*self.t.get(hop + 1)?)?;
        u64::try_from(i128::from(end) - i128::from(start)).ok()
    }
}
