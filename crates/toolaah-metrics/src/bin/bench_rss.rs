#![forbid(unsafe_code)]
//! U2.18 bench_rss (M35): drives the stack with the G7 mix, samples core RSS,
//! reports per-path percentiles and applies the W2 exit gate
//! (04-lld/02-w2-ops.md §3, 04-lld/00-bench-hooks.md §2).
//!
//! std only: `toolaah-metrics` takes no new `[dependencies]` without a CR
//! (02-shared-files §1). Exit codes: 0 gate pass, 1 gate fail, 2 usage error
//! or stack not reachable. U3.11-15 call it through `ops/bench/common/`.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// One request of the G7 mix. `{id}` in `uri`, `headers` and `body` is
/// replaced by a per-request sequence number.
struct Req {
    /// Report label.
    path: &'static str,
    method: &'static str,
    uri: &'static str,
    /// Extra header lines, each ending in CRLF.
    headers: &'static str,
    body: &'static str,
}

// Request table: routes from contracts/openapi (server base /v1).
const HEALTHZ: Req = Req {
    path: "healthz",
    method: "GET",
    uri: "/v1/healthz",
    headers: "",
    body: "",
};
const STATUS: Req = Req {
    path: "status",
    method: "GET",
    uri: "/v1/status",
    headers: "",
    body: "",
};
const UI_SAVE: Req = Req {
    path: "ui_save",
    method: "PATCH",
    uri: "/v1/trades/{id}",
    headers: "If-Match: *\r\nContent-Type: application/json\r\n",
    body: "{\"note\":\"bench_rss\"}",
};
const ALLOT_RUN: Req = Req {
    path: "allot_run",
    method: "POST",
    uri: "/v1/allotments/run",
    headers: "Idempotency-Key: bench-rss-{id}\r\nContent-Type: application/json\r\n",
    body: "{}",
};
/// The body is `UPLOAD_BYTES` streamed in paced `UPLOAD_CHUNK` writes.
const UPLOAD: Req = Req {
    path: "upload",
    method: "POST",
    uri: "/v1/allotments/manual",
    headers: "Idempotency-Key: bench-rss-{id}\r\n\
              Content-Type: application/vnd.openxmlformats-officedocument.spreadsheetml.sheet\r\n",
    body: "",
};
/// Sent with the bridge bearer from `--bearer-file`.
const AI_INBOUND: Req = Req {
    path: "ai_inbound",
    method: "POST",
    uri: "/v1/wa/inbound",
    headers: "Idempotency-Key: bench-rss-{id}\r\nX-Elapsed-Ms: 0\r\nX-Budget-Ms: 60000\r\n\
              Content-Type: application/json\r\n",
    body: "{\"msg_id\":\"bench-rss-{id}\",\"chat_jid\":\"bench@g.us\",\"sender\":\"bench\",\
           \"ts\":\"2026-01-01T00:00:00Z\",\"text\":\"bench_rss\",\"edited\":false}",
};
/// UI saves sent while the upload is in flight are reported under this path.
const UI_SAVE_DURING_UPLOAD: &str = "ui_save_during_upload";
const REPORT_PATHS: [&str; 5] = [
    UI_SAVE.path,
    UI_SAVE_DURING_UPLOAD,
    ALLOT_RUN.path,
    UPLOAD.path,
    AI_INBOUND.path,
];

// G7 mix (00-bench-hooks §2).
const BURST_SAVES: usize = 20;
const AI_BURST: usize = 4;
const BURST_EVERY: Duration = Duration::from_secs(5);
const UPLOAD_BYTES: usize = 10 * 1024 * 1024;
const UPLOAD_CHUNK: usize = 64 * 1024;
/// 160 chunks 25 ms apart: the 10 MB stays in flight for about 4 s.
const UPLOAD_CHUNK_GAP: Duration = Duration::from_millis(25);

/// Latency samples are u32 microseconds, at most this many per path (4 MB).
/// Later samples are counted as dropped and the report says so.
const SAMPLE_CAP_PER_PATH: usize = 1_000_000;
/// G7: p50/p95 need n >= 200; p99 is indicative below n = 1,000.
const MIN_SAMPLES: usize = 200;
const P99_FIRM_SAMPLES: usize = 1_000;

// Gate numbers (W2 exit, 02-w2-ops §3; trace.csv NFR-2, NFR-19; 07-test-plan NFR-1).
const MIB: u64 = 1024 * 1024;
const RSS_MAX_LIMIT: u64 = 1024 * MIB;
const RSS_STEADY_LIMIT: u64 = 665 * MIB;
const RSS_ALARM: u64 = 850 * MIB;
const UI_SAVE_P99_LIMIT_US: u32 = 300_000;
const NFR1_P95_LIMIT_US: u32 = 8_000_000;
const NFR1_MAX_LIMIT_US: u32 = 60_000_000;
const TOOL_PEAK_LIMIT: u64 = 256 * MIB;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// AI replies are due in < 60 s.
const IO_TIMEOUT: Duration = Duration::from_secs(65);
const DEFECTS: &str = "evidence/U2.18/defects.md";

const USAGE: &str = "\
usage: bench_rss [--target <host:port>] [--duration-s <n>] [--interval-s <n>]
                 [--cgroup-file <path>] [--bearer-file <path>] [--help]

  --target <host:port>   core address (default 127.0.0.1:8080)
  --duration-s <n>       run length in seconds (default 1800)
  --interval-s <n>       core RSS sample interval in seconds (default 10)
  --cgroup-file <path>   cgroup v2 memory.current file to read core RSS bytes from
  --bearer-file <path>   file holding the bridge bearer for /v1/wa/inbound;
                         without it the AI burst is skipped
  --help                 print this help and exit

exit: 0 gate pass, 1 gate fail, 2 usage error or stack not reachable
";

/// Monotonic now for request timing and run pacing.
// The one real-clock site in this binary: `toolaah-metrics` may not depend on
// `toolaah-clock` (no `[dependencies]` change without a CR, 02-shared-files
// §1), so it reads std here, as SystemClock::new does in contracts/clock.
#[allow(clippy::disallowed_methods)]
fn now() -> Instant {
    Instant::now()
}

#[derive(Debug)]
struct Config {
    target: String,
    duration: Duration,
    interval: Duration,
    cgroup_file: Option<String>,
    bearer_file: Option<String>,
}

enum Cli {
    Run(Config),
    Help,
}

fn parse_args(args: &[String]) -> Result<Cli, String> {
    let mut cfg = Config {
        target: "127.0.0.1:8080".to_string(),
        duration: Duration::from_secs(1800),
        interval: Duration::from_secs(10),
        cgroup_file: None,
        bearer_file: None,
    };
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "--help" => return Ok(Cli::Help),
            "--target" => cfg.target = value(&mut it, flag)?.to_string(),
            "--duration-s" => cfg.duration = seconds(flag, value(&mut it, flag)?)?,
            "--interval-s" => cfg.interval = seconds(flag, value(&mut it, flag)?)?,
            "--cgroup-file" => cfg.cgroup_file = Some(value(&mut it, flag)?.to_string()),
            "--bearer-file" => cfg.bearer_file = Some(value(&mut it, flag)?.to_string()),
            other => return Err(format!("unknown flag {other:?}")),
        }
    }
    Ok(Cli::Run(cfg))
}

fn value<'a>(it: &mut std::slice::Iter<'a, String>, flag: &str) -> Result<&'a str, String> {
    it.next()
        .map(String::as_str)
        .ok_or_else(|| format!("{flag} needs a value"))
}

fn seconds(flag: &str, value: &str) -> Result<Duration, String> {
    match value.parse::<u64>() {
        Ok(n) if n > 0 => Ok(Duration::from_secs(n)),
        _ => Err(format!(
            "{flag}: bad value {value:?}, want whole seconds >= 1"
        )),
    }
}

struct Response {
    status: u16,
    body: String,
}

impl Response {
    fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

fn connect(target: &str) -> io::Result<TcpStream> {
    let mut last = io::Error::new(io::ErrorKind::NotFound, "target resolves to no address");
    for addr in target.to_socket_addrs()? {
        match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
            Ok(stream) => {
                stream.set_read_timeout(Some(IO_TIMEOUT))?;
                stream.set_write_timeout(Some(IO_TIMEOUT))?;
                stream.set_nodelay(true)?;
                return Ok(stream);
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn request_head(req: &Req, target: &str, id: &str, bearer: Option<&str>, len: usize) -> String {
    let mut head = format!(
        "{} {} HTTP/1.1\r\nHost: {target}\r\nConnection: close\r\nContent-Length: {len}\r\n{}",
        req.method,
        req.uri.replace("{id}", id),
        req.headers.replace("{id}", id),
    );
    if let Some(token) = bearer {
        head.push_str("Authorization: Bearer ");
        head.push_str(token);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    head
}

/// One HTTP/1.1 exchange on a new connection; `write_body` writes the body.
fn exchange(
    target: &str,
    head: &str,
    write_body: impl FnOnce(&mut TcpStream) -> io::Result<()>,
) -> io::Result<Response> {
    let mut stream = connect(target)?;
    stream.write_all(head.as_bytes())?;
    write_body(&mut stream)?;
    stream.flush()?;
    read_response(stream)
}

fn read_response(stream: TcpStream) -> io::Result<Response> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let status = line
        .strip_prefix("HTTP/1.")
        .and_then(|rest| rest.get(2..5))
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("no HTTP response (got {:?})", line.trim_end()),
            )
        })?;
    let mut content_length = None;
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        let header = line.trim_end();
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            content_length = value.trim().parse::<u64>().ok();
        }
    }
    let mut body = Vec::new();
    match content_length {
        Some(len) => reader.take(len).read_to_end(&mut body)?,
        None => reader.read_to_end(&mut body)?,
    };
    Ok(Response {
        status,
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}

fn send(target: &str, req: &Req, id: u64, bearer: Option<&str>) -> io::Result<Response> {
    let id = id.to_string();
    let body = req.body.replace("{id}", &id);
    let head = request_head(req, target, &id, bearer, body.len());
    exchange(target, &head, |stream| stream.write_all(body.as_bytes()))
}

/// Streams the 10 MB upload as paced 64 KB chunks: chunk i is due at
/// i * `UPLOAD_CHUNK_GAP` after the first.
fn send_upload(target: &str, id: u64) -> io::Result<Response> {
    let head = request_head(&UPLOAD, target, &id.to_string(), None, UPLOAD_BYTES);
    exchange(target, &head, |stream| {
        let chunk = vec![0u8; UPLOAD_CHUNK];
        let start = now();
        let mut sent = 0;
        let mut due = Duration::ZERO;
        while sent < UPLOAD_BYTES {
            let elapsed = now().duration_since(start);
            if due > elapsed {
                thread::sleep(due - elapsed);
            }
            let len = UPLOAD_CHUNK.min(UPLOAD_BYTES - sent);
            stream.write_all(&chunk[..len])?;
            sent += len;
            due += UPLOAD_CHUNK_GAP;
        }
        Ok(())
    })
}

#[derive(Debug, Default, Clone)]
struct PathStats {
    /// Durations of 2xx requests in microseconds, at most `SAMPLE_CAP_PER_PATH`.
    samples: Vec<u32>,
    dropped: u64,
    errors: u64,
}

impl PathStats {
    fn record(&mut self, us: u32) {
        if self.samples.len() < SAMPLE_CAP_PER_PATH {
            self.samples.push(us);
        } else {
            self.dropped += 1;
        }
    }
}

fn micros(d: Duration) -> u32 {
    u32::try_from(d.as_micros()).unwrap_or(u32::MAX)
}

/// Shared state of one run.
struct Load {
    target: String,
    bearer: Option<String>,
    paths: Mutex<BTreeMap<&'static str, PathStats>>,
    stop: AtomicBool,
    uploading: AtomicBool,
    next_id: AtomicU64,
}

impl Load {
    fn id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// Times `call` client-side; non-2xx and transport errors count as errors.
    fn timed(&self, path: &'static str, call: impl FnOnce() -> io::Result<Response>) {
        let start = now();
        let result = call();
        let us = micros(now().duration_since(start));
        let mut paths = self.paths.lock().unwrap_or_else(PoisonError::into_inner);
        let stats = paths.entry(path).or_default();
        match result {
            Ok(resp) if resp.ok() => stats.record(us),
            _ => stats.errors += 1,
        }
    }

    fn ui_save(&self) {
        let path = if self.uploading.load(Ordering::SeqCst) {
            UI_SAVE_DURING_UPLOAD
        } else {
            UI_SAVE.path
        };
        self.timed(path, || send(&self.target, &UI_SAVE, self.id(), None));
    }

    /// Sleeps up to `d` in short slices, returning early once the run stops.
    fn pause(&self, d: Duration) {
        let end = now() + d;
        while !self.stopped() {
            let left = end.saturating_duration_since(now());
            if left.is_zero() {
                break;
            }
            thread::sleep(left.min(Duration::from_millis(50)));
        }
    }
}

fn steady_saves(load: &Load) {
    while !load.stopped() {
        load.ui_save();
    }
}

fn ui_bursts(load: &Load) {
    while !load.stopped() {
        thread::scope(|s| {
            for _ in 0..BURST_SAVES {
                s.spawn(|| load.ui_save());
            }
            s.spawn(|| {
                load.timed(ALLOT_RUN.path, || {
                    send(&load.target, &ALLOT_RUN, load.id(), None)
                })
            });
        });
        load.pause(BURST_EVERY);
    }
}

fn ai_bursts(load: &Load, bearer: &str) {
    while !load.stopped() {
        thread::scope(|s| {
            for _ in 0..AI_BURST {
                s.spawn(|| {
                    load.timed(AI_INBOUND.path, || {
                        send(&load.target, &AI_INBOUND, load.id(), Some(bearer))
                    })
                });
            }
        });
        load.pause(BURST_EVERY);
    }
}

fn one_upload(load: &Load, after: Duration) {
    load.pause(after);
    if load.stopped() {
        return;
    }
    load.uploading.store(true, Ordering::SeqCst);
    load.timed(UPLOAD.path, || send_upload(&load.target, load.id()));
    load.uploading.store(false, Ordering::SeqCst);
}

// SEAM (U2.18): every core RSS and t0..t7 hop read goes through this trait.
// RSS comes from the top-level `rss_bytes` core serves in GET /v1/status
// (CR-099, `VmRSS`) plus an optional cgroup file; hops still have no source.
// See evidence/U2.18/defects.md and evidence/CR-099/defects.md.
trait CoreSource: Sync {
    /// Core RSS bytes: the larger value the sources give, or None.
    fn rss_bytes(&self) -> Option<u64>;
    /// e2e t0->t7 microseconds per path, or None when no hop source exists.
    fn hops(&self) -> Option<BTreeMap<String, Vec<u32>>>;
}

struct HttpSource {
    target: String,
    cgroup_file: Option<String>,
}

impl CoreSource for HttpSource {
    fn rss_bytes(&self) -> Option<u64> {
        let status = send(&self.target, &STATUS, 0, None)
            .ok()
            .filter(Response::ok)
            .and_then(|resp| parse_rss_bytes(&resp.body));
        let cgroup = self.cgroup_file.as_deref().and_then(read_cgroup_bytes);
        status.max(cgroup)
    }

    fn hops(&self) -> Option<BTreeMap<String, Vec<u32>>> {
        None
    }
}

/// The first JSON number after the key `"rss_bytes"` (no JSON crate).
fn parse_rss_bytes(body: &str) -> Option<u64> {
    const KEY: &str = "\"rss_bytes\"";
    let rest = &body[body.find(KEY)? + KEY.len()..];
    let rest = rest.trim_start().strip_prefix(':')?.trim_start();
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

fn read_cgroup_bytes(path: &str) -> Option<u64> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

#[derive(Debug, Default)]
struct RssSeries {
    /// (time since run start, core RSS bytes).
    samples: Vec<(Duration, u64)>,
    missing: u64,
}

fn sample_rss(load: &Load, src: &dyn CoreSource, interval: Duration, start: Instant) -> RssSeries {
    let mut series = RssSeries::default();
    let mut due = Duration::ZERO;
    while !load.stopped() {
        match src.rss_bytes() {
            Some(bytes) => series.samples.push((now().duration_since(start), bytes)),
            None => series.missing += 1,
        }
        due += interval;
        load.pause(due.saturating_sub(now().duration_since(start)));
    }
    series
}

struct RunData {
    duration: Duration,
    paths: BTreeMap<&'static str, PathStats>,
    rss: RssSeries,
    hops: Option<BTreeMap<String, Vec<u32>>>,
    ai_skipped: bool,
    tool_peak: Option<u64>,
}

fn run_load(cfg: &Config, bearer: Option<String>, src: &dyn CoreSource) -> RunData {
    let load = Load {
        target: cfg.target.clone(),
        bearer,
        paths: Mutex::new(BTreeMap::new()),
        stop: AtomicBool::new(false),
        uploading: AtomicBool::new(false),
        next_id: AtomicU64::new(1),
    };
    let load = &load;
    let start = now();
    let rss = thread::scope(|s| {
        s.spawn(move || steady_saves(load));
        s.spawn(move || ui_bursts(load));
        if let Some(bearer) = load.bearer.as_deref() {
            s.spawn(move || ai_bursts(load, bearer));
        }
        s.spawn(move || one_upload(load, cfg.duration / 10));
        let rss = s.spawn(move || sample_rss(load, src, cfg.interval, start));
        thread::sleep(cfg.duration);
        load.stop.store(true, Ordering::SeqCst);
        rss.join().unwrap_or_else(|e| std::panic::resume_unwind(e))
    });
    let paths = std::mem::take(&mut *load.paths.lock().unwrap_or_else(PoisonError::into_inner));
    RunData {
        duration: cfg.duration,
        paths,
        rss,
        hops: src.hops(),
        ai_skipped: load.bearer.is_none(),
        tool_peak: tool_peak_bytes(),
    }
}

/// This process's peak RSS (`VmHWM`), on Linux only.
fn tool_peak_bytes() -> Option<u64> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    parse_vm_hwm(&fs::read_to_string("/proc/self/status").ok()?)
}

fn parse_vm_hwm(status: &str) -> Option<u64> {
    let line = status.lines().find(|l| l.starts_with("VmHWM:"))?;
    let kib: u64 = line["VmHWM:".len()..]
        .trim()
        .strip_suffix("kB")?
        .trim()
        .parse()
        .ok()?;
    Some(kib * 1024)
}

/// Nearest-rank percentile (rank = ceil(q * n), 1-based) of sorted samples;
/// `permille` is q * 1000.
fn nearest_rank<T: Copy>(sorted: &[T], permille: usize) -> Option<T> {
    let rank = (permille * sorted.len()).div_ceil(1000).max(1);
    sorted.get(rank - 1).copied()
}

fn sorted<T: Ord + Copy>(values: &[T]) -> Vec<T> {
    let mut v = values.to_vec();
    v.sort_unstable();
    v
}

fn ms(us: u32) -> String {
    format!("{:.1} ms", f64::from(us) / 1000.0)
}

fn mib(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / MIB as f64)
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Verdict {
    Pass,
    Fail,
    Alarm,
    NotMeasured,
}

impl Verdict {
    fn label(self) -> &'static str {
        match self {
            Verdict::Pass => "PASS",
            Verdict::Fail => "FAIL",
            Verdict::Alarm => "ALARM",
            Verdict::NotMeasured => "not measured",
        }
    }
}

#[derive(Debug)]
struct Gate {
    name: String,
    verdict: Verdict,
    detail: String,
}

fn gate(name: &str, verdict: Verdict, detail: String) -> Gate {
    Gate {
        name: name.to_string(),
        verdict,
        detail,
    }
}

fn path_line(name: &str, stats: &PathStats) -> String {
    let n = stats.samples.len();
    let mut line = format!("path {name}: n={n} errors={}", stats.errors);
    if stats.dropped > 0 {
        line.push_str(&format!(
            " dropped={} (past the {SAMPLE_CAP_PER_PATH}-sample cap)",
            stats.dropped
        ));
    }
    if n < MIN_SAMPLES {
        line.push_str(&format!(
            " insufficient samples (n={n}, need {MIN_SAMPLES})"
        ));
        return line;
    }
    let s = sorted(&stats.samples);
    let p = |q| nearest_rank(&s, q).map_or_else(String::new, ms);
    line.push_str(&format!(" p50={} p95={} p99={}", p(500), p(950), p(990)));
    if n < P99_FIRM_SAMPLES {
        line.push_str(" (p99 indicative)");
    }
    line
}

fn ui_save_gate(name: &str, stats: Option<&PathStats>) -> Gate {
    let title = format!("{name} p99");
    let n = stats.map_or(0, |s| s.samples.len());
    let Some(p99) = stats
        .filter(|_| n >= MIN_SAMPLES)
        .and_then(|s| nearest_rank(&sorted(&s.samples), 990))
    else {
        return gate(
            &title,
            Verdict::Fail,
            format!("insufficient samples (n={n}, need {MIN_SAMPLES})"),
        );
    };
    let verdict = if p99 <= UI_SAVE_P99_LIMIT_US {
        Verdict::Pass
    } else {
        Verdict::Fail
    };
    let indicative = if n < P99_FIRM_SAMPLES {
        ", indicative"
    } else {
        ""
    };
    gate(
        &title,
        verdict,
        format!(
            "{} (n={n}{indicative}), limit <= {} (NFR-2)",
            ms(p99),
            ms(UI_SAVE_P99_LIMIT_US)
        ),
    )
}

fn rss_gates(series: &RssSeries, duration: Duration) -> Vec<Gate> {
    let Some(max) = series.samples.iter().map(|&(_, b)| b).max() else {
        return vec![
            gate("RSS max", Verdict::Fail, "no RSS samples".to_string()),
            gate("RSS steady", Verdict::Fail, "no RSS samples".to_string()),
            gate(
                "RSS alarm",
                Verdict::NotMeasured,
                "no RSS samples".to_string(),
            ),
        ];
    };
    let max_gate = gate(
        "RSS max",
        if max < RSS_MAX_LIMIT {
            Verdict::Pass
        } else {
            Verdict::Fail
        },
        format!("{}, limit < {} (NFR-19)", mib(max), mib(RSS_MAX_LIMIT)),
    );
    let warmup = duration / 10;
    let after: Vec<u64> = series
        .samples
        .iter()
        .filter(|&&(at, _)| at >= warmup)
        .map(|&(_, b)| b)
        .collect();
    let steady_gate = match nearest_rank(&sorted(&after), 500) {
        Some(steady) => gate(
            "RSS steady",
            if steady <= RSS_STEADY_LIMIT {
                Verdict::Pass
            } else {
                Verdict::Fail
            },
            format!(
                "{} median after the first 10%, limit <= {} (NFR-19)",
                mib(steady),
                mib(RSS_STEADY_LIMIT)
            ),
        ),
        None => gate(
            "RSS steady",
            Verdict::Fail,
            "no RSS samples after the first 10% of the run".to_string(),
        ),
    };
    let alarm_gate = if max >= RSS_ALARM {
        gate(
            "RSS alarm",
            Verdict::Alarm,
            format!("max {} >= {} alarm", mib(max), mib(RSS_ALARM)),
        )
    } else {
        gate(
            "RSS alarm",
            Verdict::Pass,
            format!("max {} < {} alarm", mib(max), mib(RSS_ALARM)),
        )
    };
    vec![max_gate, steady_gate, alarm_gate]
}

fn nfr1_gate(hops: Option<&BTreeMap<String, Vec<u32>>>) -> Gate {
    let Some(ai) = hops.and_then(|h| h.get(AI_INBOUND.path)) else {
        return gate(
            "NFR-1",
            Verdict::NotMeasured,
            format!("no {} hop data (see {DEFECTS})", AI_INBOUND.path),
        );
    };
    let n = ai.len();
    let s = sorted(ai);
    let (true, Some(p95), Some(&max)) = (n >= MIN_SAMPLES, nearest_rank(&s, 950), s.last()) else {
        return gate(
            "NFR-1",
            Verdict::Fail,
            format!("insufficient samples (n={n}, need {MIN_SAMPLES})"),
        );
    };
    let verdict = if p95 <= NFR1_P95_LIMIT_US && max < NFR1_MAX_LIMIT_US {
        Verdict::Pass
    } else {
        Verdict::Fail
    };
    gate(
        "NFR-1",
        verdict,
        format!(
            "{} e2e p95 {}, limit <= {}; max {}, limit < {}",
            AI_INBOUND.path,
            ms(p95),
            ms(NFR1_P95_LIMIT_US),
            ms(max),
            ms(NFR1_MAX_LIMIT_US)
        ),
    )
}

fn tool_peak_gate(peak: Option<u64>) -> Gate {
    match peak {
        Some(bytes) => gate(
            "tool peak RSS",
            if bytes <= TOOL_PEAK_LIMIT {
                Verdict::Pass
            } else {
                Verdict::Fail
            },
            format!("VmHWM {}, limit <= {}", mib(bytes), mib(TOOL_PEAK_LIMIT)),
        ),
        None => gate(
            "tool peak RSS",
            Verdict::NotMeasured,
            "VmHWM is read on Linux only".to_string(),
        ),
    }
}

/// Writes the report; returns the exit status, 0 when no gate line FAILs.
fn report(data: &RunData, out: &mut dyn Write) -> io::Result<u8> {
    let empty = PathStats::default();
    for name in REPORT_PATHS {
        if name == AI_INBOUND.path && data.ai_skipped {
            writeln!(out, "path {name}: skipped (no --bearer-file)")?;
        } else {
            writeln!(
                out,
                "{}",
                path_line(name, data.paths.get(name).unwrap_or(&empty))
            )?;
        }
    }
    let rss = &data.rss;
    let max = rss.samples.iter().map(|&(_, b)| b).max();
    writeln!(
        out,
        "rss: samples={} missing={} max={}",
        rss.samples.len(),
        rss.missing,
        max.map_or_else(|| "-".to_string(), mib)
    )?;
    match &data.hops {
        None => writeln!(out, "hops t0..t7: not available (see {DEFECTS})")?,
        Some(hops) => {
            for (path, e2e) in hops {
                let s = sorted(e2e);
                let fmt = |v: Option<u32>| v.map_or_else(|| "-".to_string(), ms);
                writeln!(
                    out,
                    "hops {path} e2e t0->t7: n={} p95={} max={}",
                    s.len(),
                    fmt(nearest_rank(&s, 950)),
                    fmt(s.last().copied())
                )?;
            }
        }
    }
    let mut gates = rss_gates(rss, data.duration);
    gates.push(ui_save_gate(UI_SAVE.path, data.paths.get(UI_SAVE.path)));
    gates.push(ui_save_gate(
        UI_SAVE_DURING_UPLOAD,
        data.paths.get(UI_SAVE_DURING_UPLOAD),
    ));
    gates.push(nfr1_gate(data.hops.as_ref()));
    gates.push(tool_peak_gate(data.tool_peak));
    for g in &gates {
        writeln!(out, "gate {}: {} ({})", g.name, g.verdict.label(), g.detail)?;
    }
    let pass = gates.iter().all(|g| g.verdict != Verdict::Fail);
    writeln!(out, "verdict: {}", if pass { "PASS" } else { "FAIL" })?;
    Ok(if pass { 0 } else { 1 })
}

fn read_bearer(path: &str) -> Result<String, String> {
    let token = fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    let token = token.trim();
    if token.is_empty() {
        return Err(format!("{path} is empty"));
    }
    Ok(token.to_string())
}

/// The whole tool; `main` passes the process args and std streams.
fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let cfg = match parse_args(args) {
        Ok(Cli::Help) => {
            let _ = write!(out, "{USAGE}");
            return 0;
        }
        Ok(Cli::Run(cfg)) => cfg,
        Err(e) => {
            let _ = write!(err, "bench_rss: {e}\n{USAGE}");
            return 2;
        }
    };
    let bearer = match cfg.bearer_file.as_deref().map(read_bearer).transpose() {
        Ok(bearer) => bearer,
        Err(e) => {
            let _ = writeln!(err, "bench_rss: --bearer-file: {e}");
            return 2;
        }
    };
    if let Err(e) = send(&cfg.target, &HEALTHZ, 0, None) {
        let _ = writeln!(err, "bench_rss: stack not reachable at {}: {e}", cfg.target);
        return 2;
    }
    let _ = writeln!(
        out,
        "bench_rss: G7 mix against {} for {}s, RSS every {}s",
        cfg.target,
        cfg.duration.as_secs(),
        cfg.interval.as_secs()
    );
    let src = HttpSource {
        target: cfg.target.clone(),
        cgroup_file: cfg.cgroup_file.clone(),
    };
    let data = run_load(&cfg, bearer, &src);
    match report(&data, out) {
        Ok(code) => code,
        Err(e) => {
            let _ = writeln!(err, "bench_rss: cannot write the report: {e}");
            2
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    ExitCode::from(run(&args, &mut io::stdout(), &mut io::stderr()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// Fake core on 127.0.0.1:0: 200 for every request; `/v1/status` carries
    /// `rss_bytes`.
    fn fake_core(rss: u64) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind fake core");
        let addr = listener.local_addr().expect("fake core addr").to_string();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                thread::spawn(move || serve(stream, rss));
            }
        });
        addr
    }

    fn serve(stream: TcpStream, rss: u64) -> io::Result<()> {
        let mut reader = BufReader::new(stream.try_clone()?);
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let uri = line.split_whitespace().nth(1).unwrap_or("").to_string();
        let mut len = 0;
        loop {
            line.clear();
            if reader.read_line(&mut line)? == 0 || line.trim_end().is_empty() {
                break;
            }
            if let Some((name, value)) = line.trim_end().split_once(':')
                && name.eq_ignore_ascii_case("content-length")
            {
                len = value.trim().parse().unwrap_or(0);
            }
        }
        io::copy(&mut reader.take(len), &mut io::sink())?;
        let body = if uri == STATUS.uri {
            format!("{{\"items\":[{{\"rss_bytes\": {rss}}}],\"next_cursor\":null}}")
        } else {
            "{}".to_string()
        };
        let mut stream = stream;
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    fn closed_port() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr").to_string();
        drop(listener);
        addr
    }

    fn temp_file(name: &str, contents: &str) -> String {
        let path = std::env::temp_dir().join(format!("bench_rss_{}_{name}", std::process::id()));
        fs::write(&path, contents).expect("write temp file");
        path.to_string_lossy().into_owned()
    }

    fn stats(samples: Vec<u32>) -> PathStats {
        PathStats {
            samples,
            ..PathStats::default()
        }
    }

    /// A run whose gates all pass, for tests that change one input.
    fn passing_run() -> RunData {
        let mut paths = BTreeMap::new();
        paths.insert(UI_SAVE.path, stats(vec![100_000; 1000]));
        paths.insert(UI_SAVE_DURING_UPLOAD, stats(vec![100_000; 1000]));
        RunData {
            duration: Duration::from_secs(100),
            paths,
            rss: series(&[500, 500, 500]),
            hops: None,
            ai_skipped: true,
            tool_peak: Some(10 * MIB),
        }
    }

    /// RSS samples in MiB, 10 s apart from t = 0.
    fn series(mib_values: &[u64]) -> RssSeries {
        RssSeries {
            samples: mib_values
                .iter()
                .enumerate()
                .map(|(i, &m)| (Duration::from_secs(10 * i as u64), m * MIB))
                .collect(),
            missing: 0,
        }
    }

    fn report_of(data: &RunData) -> (u8, String) {
        let mut out = Vec::new();
        let code = report(data, &mut out).expect("report");
        (code, String::from_utf8(out).expect("utf8 report"))
    }

    fn verdict(gates: &[Gate], name: &str) -> Verdict {
        gates
            .iter()
            .find(|g| g.name == name)
            .map(|g| g.verdict)
            .expect("gate line")
    }

    fn ai_hops(us: Vec<u32>) -> BTreeMap<String, Vec<u32>> {
        BTreeMap::from([(AI_INBOUND.path.to_string(), us)])
    }

    #[test]
    fn at_nfr_1_a() {
        let pass = ai_hops(vec![5_000_000; 200]);
        let g = nfr1_gate(Some(&pass));
        assert_eq!(g.verdict, Verdict::Pass, "{g:?}");
        assert!(g.detail.contains("p95 5000.0 ms") && g.detail.contains("max 5000.0 ms"));

        let mut slow = vec![5_000_000; 200];
        slow[0] = 60_000_000;
        assert_eq!(nfr1_gate(Some(&ai_hops(slow))).verdict, Verdict::Fail);
        let mut under = vec![5_000_000; 200];
        under[0] = 59_999_000;
        assert_eq!(nfr1_gate(Some(&ai_hops(under))).verdict, Verdict::Pass);
        assert_eq!(
            nfr1_gate(Some(&ai_hops(vec![8_001_000; 200]))).verdict,
            Verdict::Fail
        );

        let mut with_hops = passing_run();
        with_hops.hops = Some(pass);
        let (code, text) = report_of(&with_hops);
        assert!(
            text.contains("hops ai_inbound e2e t0->t7: n=200 p95=5000.0 ms max=5000.0 ms"),
            "{text}"
        );
        assert!(text.contains("gate NFR-1: PASS"), "{text}");
        assert_eq!(code, 0);

        let (code, text) = report_of(&passing_run());
        assert!(
            text.contains("hops t0..t7: not available (see evidence/U2.18/defects.md)"),
            "{text}"
        );
        assert!(text.contains("gate NFR-1: not measured"), "{text}");
        assert_eq!(code, 0, "absent hop data does not change the exit status");
        let mut failing = passing_run();
        failing.rss = series(&[2000]);
        assert_eq!(report_of(&failing).0, 1, "and does not mask a FAIL");
    }

    #[test]
    fn at_nfr_2_a() {
        let thousand: Vec<u32> = (1..=1000).collect();
        assert_eq!(nearest_rank(&thousand, 500), Some(500));
        assert_eq!(nearest_rank(&thousand, 950), Some(950));
        assert_eq!(nearest_rank(&thousand, 990), Some(990));
        let two_hundred: Vec<u32> = (1..=200).collect();
        assert_eq!(nearest_rank(&two_hundred, 990), Some(198));
        assert_eq!(nearest_rank(&two_hundred, 950), Some(190));

        for path in [UI_SAVE.path, UI_SAVE_DURING_UPLOAD] {
            let mut slow = passing_run();
            slow.paths.insert(path, stats(vec![301_000; 1000]));
            let (code, text) = report_of(&slow);
            assert!(
                text.contains(&format!("gate {path} p99: FAIL (301.0 ms")),
                "{text}"
            );
            assert_eq!(code, 1);

            let mut at_limit = passing_run();
            at_limit.paths.insert(path, stats(vec![300_000; 1000]));
            let (code, text) = report_of(&at_limit);
            assert!(
                text.contains(&format!("gate {path} p99: PASS (300.0 ms")),
                "{text}"
            );
            assert_eq!(code, 0);

            let mut few = passing_run();
            few.paths.insert(path, stats(vec![1_000; 199]));
            let (code, text) = report_of(&few);
            assert!(
                text.contains(&format!(
                    "path {path}: n=199 errors=0 insufficient samples (n=199, need 200)"
                )),
                "{text}"
            );
            assert!(
                text.contains(&format!(
                    "gate {path} p99: FAIL (insufficient samples (n=199, need 200))"
                )),
                "{text}"
            );
            assert_eq!(code, 1);

            let mut indicative = passing_run();
            indicative.paths.insert(path, stats(vec![1_000; 999]));
            let (code, text) = report_of(&indicative);
            assert!(
                text.contains(&format!(
                    "path {path}: n=999 errors=0 p50=1.0 ms p95=1.0 ms p99=1.0 ms (p99 indicative)"
                )),
                "{text}"
            );
            assert_eq!(code, 0);
        }
        assert!(!path_line("x", &stats(vec![1_000; 1000])).contains("indicative"));
        assert!(path_line("x", &stats(vec![1_000; 200])).contains("indicative"));
        let mut capped = stats(vec![1_000; 200]);
        capped.dropped = 3;
        capped.errors = 2;
        assert!(
            path_line("x", &capped).contains("errors=2 dropped=3 (past the 1000000-sample cap)")
        );
    }

    #[test]
    fn at_nfr_19_a() {
        let d = Duration::from_secs(100);
        let max_1g = rss_gates(&series(&[500, 500, 1024, 500]), d);
        assert_eq!(verdict(&max_1g, "RSS max"), Verdict::Fail);
        let steady_666 = rss_gates(&series(&[666, 666, 666]), d);
        assert_eq!(verdict(&steady_666, "RSS max"), Verdict::Pass);
        assert_eq!(verdict(&steady_666, "RSS steady"), Verdict::Fail);
        assert_eq!(
            verdict(&rss_gates(&series(&[665, 665]), d), "RSS steady"),
            Verdict::Pass
        );
        let alarm = rss_gates(&series(&[900, 600, 600, 600]), d);
        assert_eq!(verdict(&alarm, "RSS alarm"), Verdict::Alarm);
        assert!(
            alarm.iter().all(|g| g.verdict != Verdict::Fail),
            "{alarm:?}"
        );
        let none = rss_gates(&RssSeries::default(), d);
        assert_eq!(verdict(&none, "RSS max"), Verdict::Fail);

        let mut alarm_run = passing_run();
        alarm_run.rss = series(&[900, 600, 600, 600]);
        let (code, text) = report_of(&alarm_run);
        assert!(
            text.contains("gate RSS alarm: ALARM (max 900.0 MiB >= 850.0 MiB alarm)"),
            "{text}"
        );
        assert_eq!(code, 0);
        let mut empty_run = passing_run();
        empty_run.rss = RssSeries::default();
        let (code, text) = report_of(&empty_run);
        assert!(
            text.contains("gate RSS max: FAIL (no RSS samples)"),
            "{text}"
        );
        assert_eq!(code, 1);

        assert_eq!(
            parse_rss_bytes("{\"items\":[{\"name\":\"core\",\"rss_bytes\" : 734003200,\"x\":1}]}"),
            Some(734_003_200)
        );
        // CR-099: the shape core serves on GET /v1/status.
        assert_eq!(
            parse_rss_bytes(
                "{\"items\":[{\"trade_id\":1}],\"next_cursor\":null,\"rss_bytes\":73400320}"
            ),
            Some(73_400_320)
        );
        assert_eq!(parse_rss_bytes("{\"items\":[]}"), None);
        let cgroup = temp_file("memory.current", "629145600\n");
        assert_eq!(read_cgroup_bytes(&cgroup), Some(600 * MIB));

        let target = fake_core(500 * MIB);
        let with_cgroup = HttpSource {
            target: target.clone(),
            cgroup_file: Some(cgroup.clone()),
        };
        assert_eq!(with_cgroup.rss_bytes(), Some(600 * MIB), "cgroup larger");
        let small = temp_file("memory.current.small", "1024\n");
        let status_larger = HttpSource {
            target,
            cgroup_file: Some(small),
        };
        assert_eq!(status_larger.rss_bytes(), Some(500 * MIB), "status larger");
        let neither = HttpSource {
            target: closed_port(),
            cgroup_file: None,
        };
        assert_eq!(neither.rss_bytes(), None);
        assert_eq!(parse_vm_hwm("Name:\tx\nVmHWM:\t  2048 kB\n"), Some(2 * MIB));
        assert_eq!(tool_peak_gate(Some(257 * MIB)).verdict, Verdict::Fail);
        assert_eq!(tool_peak_gate(None).verdict, Verdict::NotMeasured);
    }

    #[test]
    fn rss_latency_bench_common_tooling_smoke() {
        let target = fake_core(500 * MIB);
        let bearer = temp_file("bearer", "bench-token\n");
        let args: Vec<String> = [
            "--target",
            &target,
            "--duration-s",
            "6",
            "--interval-s",
            "1",
            "--bearer-file",
            &bearer,
        ]
        .map(String::from)
        .to_vec();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run(&args, &mut out, &mut err);
        let text = String::from_utf8_lossy(&out);
        for path in REPORT_PATHS {
            assert!(text.contains(&format!("path {path}: n=")), "{path}: {text}");
        }
        assert!(text.contains("rss: samples="), "{text}");
        assert!(text.contains("gate RSS max: PASS (500.0 MiB"), "{text}");
        assert!(text.contains("verdict: PASS"), "{text}");
        assert_eq!(code, 0, "{text}{}", String::from_utf8_lossy(&err));
    }

    #[test]
    fn rss_latency_bench_common_tooling_smoke_unreachable() {
        let target = closed_port();
        let args = ["--target", &target, "--duration-s", "1"].map(String::from);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run(&args, &mut out, &mut err);
        let err = String::from_utf8_lossy(&err);
        assert_eq!(code, 2);
        assert!(
            err.contains(&format!("bench_rss: stack not reachable at {target}: ")),
            "{err}"
        );
    }

    #[test]
    fn cli_help_and_bad_flags() {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(run(&["--help".to_string()], &mut out, &mut err), 0);
        let usage = String::from_utf8_lossy(&out);
        for flag in [
            "--target",
            "--duration-s",
            "--interval-s",
            "--cgroup-file",
            "--bearer-file",
        ] {
            assert!(usage.contains(flag), "{flag}");
        }
        for bad in [
            &["--bogus"][..],
            &["--duration-s", "0"],
            &["--interval-s", "x"],
            &["--target"],
        ] {
            let args: Vec<String> = bad.iter().map(|a| a.to_string()).collect();
            let mut err = Vec::new();
            assert_eq!(run(&args, &mut Vec::new(), &mut err), 2, "{bad:?}");
            assert!(String::from_utf8_lossy(&err).contains("usage: bench_rss"));
        }
        let mut ai_skipped = passing_run();
        ai_skipped.ai_skipped = true;
        assert!(
            report_of(&ai_skipped)
                .1
                .contains("path ai_inbound: skipped (no --bearer-file)")
        );
    }
}
