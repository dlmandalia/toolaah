//! Runs the code and file paths and builds the U3.02a summary.

use super::super::lib::{GateReport, HopHistograms, LatencyPath, Recorder, Summary};
use super::driver::{DriveError, PathDriver};

/// Unit id written into `summary.json`.
pub const UNIT: &str = "U3.02a";
/// `numbers{}` keys the U3.02a summary must carry.
pub const REQUIRED_NUMBERS: [&str; 6] = [
    "code_n",
    "code_p50_ms",
    "code_p95_ms",
    "file_n",
    "file_p50_ms",
    "file_p95_ms",
];

/// One path's run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathRun {
    pub report: GateReport,
    pub hops: HopHistograms,
}

/// Both paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeFileRun {
    pub code: PathRun,
    pub file: PathRun,
}

/// Drives `path` `n` times (seq 0..n). Timeouts count as incomplete;
/// `Unsupported` stops the run. A sample of another path is counted as
/// wrong-path and not measured.
pub fn run_path(
    driver: &mut dyn PathDriver,
    path: LatencyPath,
    n: usize,
) -> Result<PathRun, DriveError> {
    let mut rec = Recorder::new();
    for seq in 0..n {
        match driver.drive(path, seq) {
            Ok(s) if s.path == path => rec.record_sample(s),
            Ok(_) => rec.record_wrong_path(path),
            Err(DriveError::Timeout { .. }) => rec.record_incomplete(path),
            Err(e) => return Err(e),
        }
    }
    Ok(PathRun {
        report: rec.report(path),
        hops: rec.hops(path),
    })
}

/// Code path then file path, `n` messages each.
pub fn run_code_file(driver: &mut dyn PathDriver, n: usize) -> Result<CodeFileRun, DriveError> {
    Ok(CodeFileRun {
        code: run_path(driver, LatencyPath::Code, n)?,
        file: run_path(driver, LatencyPath::File, n)?,
    })
}

/// The `summary.json` for a run.
pub fn summary(run: &CodeFileRun, commit: &str, image_digests: &[String]) -> Summary {
    Summary::from_reports(
        UNIT,
        commit,
        image_digests,
        &[run.code.report.clone(), run.file.report.clone()],
    )
}
