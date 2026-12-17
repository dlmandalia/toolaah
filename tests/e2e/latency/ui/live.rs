//! Live U3.02c run on the PC stack with [`RealClockDriver`] (CR-173).
//! Needs a running `compose.test.yml` stack; see `latency/ui/mod.rs`.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::time::Duration;

use super::real_clock::{
    Config, FlowRun, HttpCore, RealClockDriver, SAMPLE_N, SAVE_TIMEOUT, digest_list,
};
use super::{HOPS, Percentiles, evaluate};
use crate::replay::addrs::{self, CORE};
use crate::replay::lock::StackLock;
use crate::replay::timing::Stopwatch;
use crate::stack::{RetryPolicy, wait_healthy};

/// Where the summary goes; required, never defaulted into `evidence/`.
const SUMMARY_OUT: &str = "U302C_SUMMARY_OUT";
/// Commit of the checkout the stack images were built from.
const COMMIT: &str = "U302C_COMMIT";
/// Comma-separated image digests of the running stack.
const DIGESTS: &str = "U302C_IMAGE_DIGESTS";
/// `legal_entity.id` the run's counterparty is created under (the stack
/// seeds none and core has no create route).
const LEGAL_ENTITY: &str = "U302C_LEGAL_ENTITY_ID";

fn env(name: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| format!("{name} is not set"))
}

fn core_addr() -> Result<SocketAddr, String> {
    addrs::host_addr(CORE).ok_or_else(|| format!("{CORE} has no published host address"))
}

fn print_flow<S>(run: &FlowRun<S>, stats: &Percentiles) {
    println!(
        "u302c {:?}: attempts {} valid n {} incomplete {} p50 {} us p95 {} us p99 {} us max {} us",
        run.flow,
        run.attempts,
        stats.n,
        run.incomplete.len(),
        stats.p50_us,
        stats.p95_us,
        stats.p99_us,
        stats.max_us
    );
    let mut reasons: BTreeMap<&str, usize> = BTreeMap::new();
    for i in &run.incomplete {
        *reasons.entry(i.reason.as_str()).or_default() += 1;
    }
    for (reason, count) in reasons {
        println!("u302c {:?}:   incomplete x{count}: {reason}", run.flow);
    }
}

/// U3.02c on the real clock: save, dashboard, then re-allot, n = SAMPLE_N
/// attempts each. Writes the summary even when the run fails, and fails
/// on `Unsupported` or any gate.
#[test]
#[ignore = "needs a running compose.test.yml stack; see latency/ui/mod.rs"]
fn u3_02c_real_clock() -> Result<(), String> {
    let _lock = StackLock::acquire(Duration::from_secs(20 * 60), Duration::from_millis(100))
        .map_err(|e| format!("stack lock: {e}"))?;
    let addr = core_addr()?;
    let policy = RetryPolicy {
        attempts: NonZeroU32::MIN.saturating_add(29),
        timeout: Duration::from_secs(2),
        pause: Duration::from_secs(1),
    };
    wait_healthy(addr, "/readyz", &policy).map_err(|e| format!("{CORE} not healthy: {e}"))?;
    let out = env(SUMMARY_OUT)?;
    let commit = env(COMMIT)?;
    let digests = digest_list(&std::env::var(DIGESTS).unwrap_or_default());
    let legal_entity_id: i64 = env(LEGAL_ENTITY)?
        .trim()
        .parse()
        .map_err(|e| format!("{LEGAL_ENTITY}: {e}"))?;
    println!(
        "u302c real clock: core {addr}, n {SAMPLE_N} attempts per flow (save, dashboard, re-allot), \
         save timeout {SAVE_TIMEOUT:?}, legal entity {legal_entity_id}"
    );
    println!("u302c commit {commit}");
    println!("u302c image digests {digests:?}");
    println!(
        "u302c note: save and dashboard durations are client-side request sent -> response read \
         (loopback connect included), not M35 clock points; the stack records no save t2 -> t6"
    );

    let cfg = Config {
        n: SAMPLE_N,
        legal_entity_id,
    };
    let mut driver = RealClockDriver::new(HttpCore { addr }, Stopwatch::new(), cfg);
    let run = driver.run().map_err(|e| format!("U3.02c not run: {e}"))?;
    println!("u302c counterparty {}", run.counterparty_id);

    let report = evaluate(&run.input(&commit, digests));
    print_flow(&run.save, &report.save.stats);
    print_flow(&run.dashboard, &report.dashboard.stats);
    match &run.reallot {
        Ok(r) => print_flow(r, &report.reallot.stats),
        Err(u) => println!("u302c Reallot: {u}"),
    }
    let hops: Vec<String> = HOPS
        .iter()
        .zip(report.reallot.hop_p95_us)
        .map(|(h, v)| format!("{h:?} {v} us"))
        .collect();
    println!(
        "u302c Reallot hop p95: {} | sum {} us",
        hops.join(", "),
        report.reallot.hop_p95_sum_us
    );
    for r in &report.reasons {
        println!("u302c reason: {r:?}");
    }

    std::fs::write(&out, report.summary_json()).map_err(|e| format!("write {out}: {e}"))?;
    println!("u302c summary written to {out}, pass {}", report.pass);
    if let Err(u) = &run.reallot {
        return Err(format!("U3.02c not complete: {u}"));
    }
    if !report.pass {
        return Err(format!("U3.02c gate failed: {:?}", report.reasons));
    }
    Ok(())
}
