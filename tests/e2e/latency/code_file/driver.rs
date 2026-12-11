//! What a suite needs from a path: send message `seq` and return its
//! clock points.

use std::fmt;

use super::super::lib::{LatencyPath, Sample};

/// Why one message produced no sample.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriveError {
    /// The message was sent but no reply came; the suite counts it as
    /// incomplete and keeps going.
    Timeout { msg_id: String },
    /// The driver cannot run this path; the suite stops.
    Unsupported(LatencyPath),
}

impl fmt::Display for DriveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Timeout { msg_id } => write!(f, "no reply for {msg_id}"),
            Self::Unsupported(p) => write!(f, "driver does not run path {}", p.as_str()),
        }
    }
}

impl std::error::Error for DriveError {}

/// Drives one path, one message at a time.
pub trait PathDriver {
    fn drive(&mut self, path: LatencyPath, seq: usize) -> Result<Sample, DriveError>;
}
