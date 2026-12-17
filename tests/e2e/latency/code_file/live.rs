//! Live U3.02a run on the PC stack with [`RealClockDriver`] (CR-172).
//! Needs a running `compose.test.yml` stack; see `code_file/mod.rs`.

use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::time::Duration;

use super::super::lib::{GateReport, LatencyPath, ms_ceil};
use super::real_clock::{Config, RealClockDriver, digest_list};
use super::sample_timings::SAMPLE_N;
use super::suite::{CodeFileRun, PathRun, run_path, summary};
use crate::replay::addrs::{self, STUB};
use crate::replay::lock::StackLock;
use crate::replay::stub::Stub;
use crate::stack::{RetryPolicy, wait_healthy};

/// Where the summary goes; required, never defaulted into `evidence/`.
const SUMMARY_OUT: &str = "U302A_SUMMARY_OUT";
/// Commit of the checkout the stack images were built from.
const COMMIT: &str = "U302A_COMMIT";
/// Comma-separated image digests of the running stack.
const DIGESTS: &str = "U302A_IMAGE_DIGESTS";

fn line(r: &GateReport) -> String {
    let ms = |v: Option<u64>| v.map_or_else(|| "-".to_string(), |x| x.to_string());
    format!(
        "{}: n {} incomplete {} wrong_path {} p50 {} ms p95 {} ms p99 {} ms{} max {} ms pass {} failures {:?}",
        r.path.as_str(),
        r.n,
        r.incomplete,
        r.wrong_path,
        ms(r.p50_ms()),
        ms(r.p95_ms()),
        ms(r.p99_us.map(ms_ceil)),
        if r.p99_indicative { " (indicative)" } else { "" },
        ms(r.max_ms()),
        r.pass(),
        r.failures
    )
}

fn stub_addr() -> Result<SocketAddr, String> {
    addrs::host_addr(STUB).ok_or_else(|| format!("{STUB} has no published host address"))
}

/// AT-NFR-1-a on the real clock: code path then file path, n = SAMPLE_N
/// each. Code runs first so its numbers are printed even when File is
/// `Unsupported`. Fails, with the numbers, on `Unsupported` or any gate.
#[test]
#[ignore = "needs a running compose.test.yml stack; see latency/code_file/mod.rs"]
fn at_nfr_1_a_real_clock() -> Result<(), String> {
    let _lock = StackLock::acquire(Duration::from_secs(20 * 60), Duration::from_millis(100))
        .map_err(|e| format!("stack lock: {e}"))?;
    let addr = stub_addr()?;
    let policy = RetryPolicy {
        attempts: NonZeroU32::MIN.saturating_add(29),
        timeout: Duration::from_secs(2),
        pause: Duration::from_secs(1),
    };
    wait_healthy(addr, "/healthz", &policy).map_err(|e| format!("{STUB} not healthy: {e}"))?;
    let cfg = Config::default();
    println!(
        "u302a real clock: stub {addr}, n {SAMPLE_N} per path, wait {:?}, poll {:?}",
        cfg.wait, cfg.poll_pause
    );
    let mut driver = RealClockDriver::new(Stub::new(addr, Duration::from_secs(5)), cfg);

    let mut runs: Vec<PathRun> = Vec::new();
    let mut stopped = None;
    for path in [LatencyPath::Code, LatencyPath::File] {
        match run_path(&mut driver, path, SAMPLE_N) {
            Ok(run) => {
                println!("u302a {}", line(&run.report));
                runs.push(run);
            }
            Err(e) => {
                println!("u302a {}: {e:?} ({e})", path.as_str());
                stopped = Some(e);
                break;
            }
        }
    }
    if let Some(e) = stopped {
        return Err(format!("U3.02a not complete: {e}"));
    }
    let [code, file]: [PathRun; 2] = runs
        .try_into()
        .map_err(|r: Vec<PathRun>| format!("expected 2 path runs, got {}", r.len()))?;
    let run = CodeFileRun { code, file };

    let commit = std::env::var(COMMIT).map_err(|_| format!("{COMMIT} is not set"))?;
    let digests = digest_list(&std::env::var(DIGESTS).unwrap_or_default());
    let out = std::env::var(SUMMARY_OUT).map_err(|_| format!("{SUMMARY_OUT} is not set"))?;
    let s = summary(&run, &commit, &digests);
    std::fs::write(&out, s.to_json()).map_err(|e| format!("write {out}: {e}"))?;
    println!("u302a summary written to {out}, pass {}", s.pass);
    if !s.pass {
        return Err(format!(
            "U3.02a gate failed: {} | {}",
            line(&run.code.report),
            line(&run.file.report)
        ));
    }
    Ok(())
}
