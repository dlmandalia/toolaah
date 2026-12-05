//! Pure command builders (nothing spawns until [`run`]), the crash helper
//! (budgets §4: Linux `kill -9`, Windows `taskkill /F`), drop guards that
//! always restore a stopped / paused / killed compose service, and small
//! pure helpers (nearest-rank percentile, RFC 3339 UTC).

use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::outbound::api::{E2eError, R, fail};
use crate::stack::{COMPOSE_FILE, PROGRAM, RetryPolicy, SERVICES, wait_healthy};

/// A program and argv to run from the repo root. Building one spawns nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cmd {
    pub program: String,
    pub args: Vec<String>,
}

impl Cmd {
    pub fn argv(&self) -> Vec<&str> {
        let mut v = vec![self.program.as_str()];
        v.extend(self.args.iter().map(String::as_str));
        v
    }
}

/// `docker compose -f compose.test.yml <tail...>`.
pub fn compose_cmd(tail: &[&str]) -> Cmd {
    let mut args: Vec<String> = vec!["compose".into(), "-f".into(), COMPOSE_FILE.into()];
    args.extend(tail.iter().map(|s| (*s).to_string()));
    Cmd {
        program: PROGRAM.to_string(),
        args,
    }
}

pub fn stop_cmd(service: &str) -> Cmd {
    compose_cmd(&["stop", service])
}

/// Starts (or recreates) one service and waits for its compose health.
pub fn up_cmd(service: &str) -> Cmd {
    compose_cmd(&["up", "-d", "--wait", service])
}

pub fn pause_cmd(service: &str) -> Cmd {
    compose_cmd(&["pause", service])
}

pub fn unpause_cmd(service: &str) -> Cmd {
    compose_cmd(&["unpause", service])
}

/// Crash a compose service: `docker compose -f compose.test.yml kill -s
/// SIGKILL <service>` on both OSes (container processes are not Windows
/// processes, budgets §4).
pub fn compose_kill_cmd(service: &str) -> Cmd {
    compose_cmd(&["kill", "-s", "SIGKILL", service])
}

/// Crash a host process by pid: `kill -9 <pid>` (Linux, budgets §4).
#[cfg(unix)]
pub fn kill_command(pid: u32) -> Cmd {
    Cmd {
        program: "kill".into(),
        args: vec!["-9".into(), pid.to_string()],
    }
}

/// Crash a host process by pid: `taskkill /F /PID <pid>` (Windows, budgets §4).
#[cfg(windows)]
pub fn kill_command(pid: u32) -> Cmd {
    Cmd {
        program: "taskkill".into(),
        args: vec!["/F".into(), "/PID".into(), pid.to_string()],
    }
}

/// Repo root (compose commands run there): `tests/e2e/../..`.
pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

/// Runs `cmd` from the repo root; stdout on exit 0, else an `Err` with stderr.
pub fn run(cmd: &Cmd) -> R<String> {
    let out = Command::new(&cmd.program)
        .args(&cmd.args)
        .current_dir(repo_root())
        .output()
        .map_err(|e| E2eError(format!("spawn `{}`: {e}", cmd.argv().join(" "))))?;
    if !out.status.success() {
        return fail(format!(
            "`{}` exited {}: {}",
            cmd.argv().join(" "),
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Published address + HTTP health path of a compose service, if any.
pub fn health_of(service: &str) -> Option<(SocketAddr, &'static str)> {
    SERVICES
        .iter()
        .find(|s| s.name == service)
        .and_then(|s| Some((s.host_addr?, s.health_path?)))
}

/// Waits for one service's HTTP health (no-op for unpublished services).
pub fn wait_service(service: &str) -> R<()> {
    let Some((addr, path)) = health_of(service) else {
        return Ok(());
    };
    let policy = RetryPolicy {
        attempts: NonZeroU32::new(60).ok_or_else(|| E2eError("attempts".into()))?,
        timeout: Duration::from_secs(1),
        pause: Duration::from_millis(500),
    };
    wait_healthy(addr, path, &policy).map_err(|e| E2eError(format!("{service} not healthy: {e}")))
}

/// Restores a compose service it disturbed, on [`Restore::restore`] or,
/// failing that, on drop (even when the test fails or panics).
#[derive(Debug)]
pub struct Restore {
    service: String,
    undo: Cmd,
    done: bool,
}

impl Restore {
    fn act(service: &str, act: Cmd, undo: Cmd) -> R<Self> {
        // Arm the guard before acting, so a half-done action is still undone.
        let guard = Self {
            service: service.to_string(),
            undo,
            done: false,
        };
        run(&act)?;
        Ok(guard)
    }

    /// `docker compose stop <service>`; restore = `up -d --wait` + health.
    pub fn stop(service: &str) -> R<Self> {
        Self::act(service, stop_cmd(service), up_cmd(service))
    }

    /// `docker compose pause <service>`; restore = `unpause` + health.
    pub fn pause(service: &str) -> R<Self> {
        Self::act(service, pause_cmd(service), unpause_cmd(service))
    }

    /// `docker compose kill -s SIGKILL <service>`; restore = `up -d --wait`.
    pub fn kill(service: &str) -> R<Self> {
        Self::act(service, compose_kill_cmd(service), up_cmd(service))
    }

    /// Restores now and reports the result.
    pub fn restore(mut self) -> R<()> {
        self.done = true;
        run(&self.undo)?;
        wait_service(&self.service)
    }
}

impl Drop for Restore {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        if let Err(e) = run(&self.undo).and_then(|_| wait_service(&self.service)) {
            eprintln!("booking_post: could not restore {}: {e}", self.service);
        }
    }
}

/// Nearest-rank percentile `p_num / p_den` (e.g. 99/100) of `samples`:
/// the value at 1-based rank `ceil(p * n)` of the sorted samples.
pub fn percentile_nearest_rank(samples: &[Duration], p_num: u64, p_den: u64) -> Option<Duration> {
    if samples.is_empty() || p_den == 0 || p_num > p_den {
        return None;
    }
    let mut v = samples.to_vec();
    v.sort_unstable();
    let n = v.len() as u64;
    let rank = (p_num * n).div_ceil(p_den).max(1);
    v.get(usize::try_from(rank - 1).ok()?).copied()
}

pub fn p99_nearest_rank(samples: &[Duration]) -> Option<Duration> {
    percentile_nearest_rank(samples, 99, 100)
}

pub fn p50_nearest_rank(samples: &[Duration]) -> Option<Duration> {
    percentile_nearest_rank(samples, 50, 100)
}

/// `t` as RFC 3339 UTC with milliseconds (`2026-12-03T05:00:00.123Z`).
pub fn rfc3339_utc(t: SystemTime) -> String {
    let d = t.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = i64::try_from(d.as_secs()).unwrap_or(i64::MAX);
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    let (y, m, dd) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{dd:02}T{:02}:{:02}:{:02}.{:03}Z",
        sod / 3600,
        (sod / 60) % 60,
        sod % 60,
        d.subsec_millis()
    )
}

/// Days since 1970-01-01 to (year, month, day), proleptic Gregorian.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (
        y,
        u32::try_from(m).unwrap_or(0),
        u32::try_from(d).unwrap_or(0),
    )
}

/// The only clock reads of this suite. The Clock port rule (03-hld-test.md
/// §4) keeps product time deterministic; this black-box harness measures
/// real latency across processes (budgets §1 p99, real 10 s lease) and
/// stamps bridge-side wire times, so it needs the host's real clocks.
#[allow(clippy::disallowed_methods)]
pub fn stopwatch() -> Instant {
    Instant::now()
}

#[allow(clippy::disallowed_methods)]
pub fn host_now() -> SystemTime {
    SystemTime::now()
}

/// Microseconds since the Unix epoch on the host clock.
pub fn host_now_us() -> i64 {
    host_now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_micros()).ok())
        .unwrap_or(0)
}
