//! CR-174 live driver: the three ignored live tests (W2 overhead, W3 30 s
//! delay, W3 hang) and their HTTP and `docker` calls. Pure rules, budgets
//! and the summary renderer are in `../w2w3.rs`; this file only measures
//! and hands the numbers to them.
//!
//! Targets, all on the scratch compose project `toolaah-cr174` started by
//! `evidence/CR-174/run.sh`: the stack adapter 127.0.0.1:18081 (W2, fixtures
//! `tests/ai-fixtures`), the one-off W3 adapter 127.0.0.1:18084 (container
//! `toolaah-cr174-w3-adapter`, fixtures `tests/e2e/latency/ai/fixtures`),
//! core `GET 127.0.0.1:18080/healthz` (probe), and `docker exec` / `docker
//! top` on the W3 container (leak readings). The provider is the `mock`
//! only; no real cloud or local model is called (ruling on issue #167).
//!
//! CR-190 (D-670): the runner is now `evidence/CR-190/run.sh` (scratch
//! project `toolaah-cr190`; the W3 container keeps its CR-174 name and the
//! `CR174_*` env names stay). Every container reading runs `docker top`
//! before `docker exec ... cat /proc/1/status`, so the count never includes
//! the reader's own exec. The baseline prints its `docker top` rows. After
//! the 200 runs the process count is read at each of the 13 offsets of
//! `leak_reading_offsets()` (15, 20, ..., 75 s after the last run, all
//! always taken), each printed as `leak {case} t+{s}s: processes={n}` plus
//! the raw `docker top` rows. Threads and RSS come from the 15 s reading
//! (same tolerances); `after.processes` is the 75 s count, and
//! `settle_process_violations` adds the "last 3 equal to the baseline" rule.
//! The permit check runs after the last reading.
//!
//! The tests run one at a time (`--test-threads=1`) in name order in one
//! process. Each stores its part; whichever finishes last with all three
//! present renders `w2w3-summary.json`, checks the 1 h run cap and, only if
//! everything passed, writes the file to `CR174_U302B_DIR`.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]

use std::net::SocketAddr;
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};

use super::*;
use crate::replay::addrs;
use crate::replay::http;
use crate::replay::timing::Stopwatch;
use crate::latency::ai::WALL_CAP_MS;


/// The one process-wide real clock of the live run.
fn clock() -> &'static Stopwatch {
    static SW: OnceLock<Stopwatch> = OnceLock::new();
    SW.get_or_init(Stopwatch::new)
}

fn now_us() -> u64 {
    u64::try_from(clock().now().as_micros()).unwrap_or(u64::MAX)
}

/// Parts gathered by the three live tests (they run one at a time, in name
/// order, in one test process).
#[derive(Default)]
struct Parts {
    start_us: Option<u64>,
    w2: Option<W2Stats>,
    delay: Option<W3Case>,
    hang: Option<W3Case>,
}

fn parts() -> &'static Mutex<Parts> {
    static P: OnceLock<Mutex<Parts>> = OnceLock::new();
    P.get_or_init(|| Mutex::new(Parts::default()))
}

fn mark_start() {
    if let Ok(mut p) = parts().lock() {
        p.start_us.get_or_insert_with(now_us);
    }
}

fn adapter_addr() -> Result<SocketAddr, String> {
    addrs::host_addr(addrs::AI_ADAPTER).ok_or_else(|| "no host address for toolaah-ai-adapter".into())
}

fn core_addr() -> Result<SocketAddr, String> {
    addrs::host_addr(addrs::CORE).ok_or_else(|| "no host address for toolaah-core".into())
}

fn w3_addr() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], W3_PORT))
}

/// Inputs of every `wa_intent.keys.jsonl` entry whose fixture is `ok`.
fn w2_inputs() -> Result<Vec<Value>, String> {
    let dir = addrs::ai_fixtures_dir();
    let list = std::fs::read_to_string(dir.join("wa_intent.keys.jsonl")).map_err(|e| format!("keys.jsonl: {e}"))?;
    let mut out = Vec::new();
    for line in list.lines().filter(|l| !l.trim().is_empty()) {
        let entry: Value = serde_json::from_str(line).map_err(|e| format!("keys.jsonl: {e}"))?;
        let key = entry["key"].as_str().ok_or("keys.jsonl entry without key")?;
        let raw = std::fs::read(dir.join("wa_intent").join(format!("{key}.json")))
            .map_err(|e| format!("fixture {key}: {e}"))?;
        let fixture: Value = serde_json::from_slice(&raw).map_err(|e| format!("fixture {key}: {e}"))?;
        if fixture["outcome"] == "ok" {
            out.push(entry["input"].clone());
        }
    }
    if out.is_empty() {
        return Err("no ok fixtures in tests/ai-fixtures".into());
    }
    Ok(out)
}

fn post(addr: SocketAddr, body: &Value, timeout: Duration) -> Result<(u16, Value), String> {
    let r = http::post_json(addr, "/v1/extract", Some(body), timeout).map_err(|e| e.to_string())?;
    let v = r.json().unwrap_or(Value::Null);
    Ok((r.status, v))
}

fn docker(args: &[&str]) -> Result<String, String> {
    let out = Command::new("docker")
        .args(args)
        .output()
        .map_err(|e| format!("docker {}: {e}", args.join(" ")))?;
    if !out.status.success() {
        return Err(format!(
            "docker {} exit {:?}: {}",
            args.join(" "),
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// `docker top` of the W3 container: (process count, raw output).
fn top_container() -> Result<(u64, String), String> {
    let top = docker(&["top", W3_CONTAINER])?;
    Ok((count_top_processes(&top)?, top))
}

/// One full reading. `docker top` runs first, then `docker exec`, so the
/// count never includes the exec'd `cat` (CR-190 spec req 1).
fn read_container() -> Result<(ProcReading, String), String> {
    let top = docker(&["top", W3_CONTAINER])?;
    let (rss_kib, threads) = parse_proc_status(&docker(&["exec", W3_CONTAINER, "cat", "/proc/1/status"])?)?;
    let processes = count_top_processes(&top)?;
    Ok((
        ProcReading {
            rss_kib,
            threads,
            processes,
        },
        top,
    ))
}

fn print_top(top: &str) {
    for line in top.lines().filter(|l| !l.trim().is_empty()) {
        println!("  {line}");
    }
}

fn live_w2() -> Result<W2Stats, String> {
    mark_start();
    let addr = adapter_addr()?;
    let inputs = w2_inputs()?;
    println!("w2: {} ok fixtures, {W2_CALLS} calls to {addr}, one at a time", inputs.len());
    let mut results = Vec::new();
    for seq in 1..=W2_CALLS {
        let input = &inputs[((seq - 1) as usize) % inputs.len()];
        let body = extract_body(input, "mock", &format!("cr174-w2-{seq}"));
        let t3 = now_us();
        let reply = post(addr, &body, CLIENT_TIMEOUT);
        let t4 = now_us();
        let r = match reply {
            Ok((code, v)) => w2_sample(seq, t3, t4, code, &v),
            Err(e) => Err(fail(seq, format!("transport: {e}"))),
        };
        if let Err(f) = &r {
            println!("w2 failure: seq {} {}", f.seq, f.reason);
        }
        results.push(r);
    }
    let s = w2_stats(&results);
    println!(
        "w2_overhead n={} failures={} p50_us={} p99_us={} max_us={} provider_p50_ms={} provider_p99_ms={} round_trip_p50_us={} round_trip_p99_us={}",
        s.n,
        s.failures.len(),
        s.overhead_p50_us,
        s.overhead_p99_us,
        s.overhead_max_us,
        s.provider_p50_ms,
        s.provider_p99_ms,
        s.round_trip_p50_us,
        s.round_trip_p99_us
    );
    println!("w2: t0..t2 and t5..t7 (core render) not measurable on this base (no AI fallback in core)");
    Ok(s)
}

fn probe_adapter(seq: &str) -> ProbeResult {
    let body = extract_body(&json!({"text": "CR-174 probe"}), "mock:ok", seq);
    let t = now_us();
    let r = post(w3_addr(), &body, CLIENT_TIMEOUT);
    let end = now_us();
    let (ok, detail) = match r {
        Ok((code, v)) => (adapter_probe_ok(code, &v), format!("http {code} status {}", v["status"])),
        Err(e) => (false, e),
    };
    ProbeResult {
        ok,
        wall_ms: ceil_ms(end.saturating_sub(t)),
        end_us: end,
        detail,
    }
}

fn probe_core(addr: SocketAddr) -> ProbeResult {
    let t = now_us();
    let r = http::get(addr, "/healthz", CLIENT_TIMEOUT);
    let end = now_us();
    let (ok, detail) = match r {
        Ok(resp) => (core_probe_ok(resp.status), format!("http {}", resp.status)),
        Err(e) => (false, e.to_string()),
    };
    ProbeResult {
        ok,
        wall_ms: ceil_ms(end.saturating_sub(t)),
        end_us: end,
        detail,
    }
}

fn w3_one(case: &str, input: &Value, seq: u64, core: SocketAddr) -> W3Run {
    let body = extract_body(input, "mock", &format!("cr174-w3-{case}-{seq}"));
    let t3 = now_us();
    let slow = thread::spawn(move || {
        let r = post(w3_addr(), &body, W3_CLIENT_TIMEOUT);
        (r, now_us())
    });
    thread::sleep(PROBE_AFTER);
    let adapter_probe = probe_adapter(&format!("cr174-w3-{case}-{seq}-probe"));
    let core_probe = probe_core(core);
    let (reply, t4) = match slow.join() {
        Ok(x) => x,
        Err(_) => (Err("slow call thread panicked".to_string()), now_us()),
    };
    let (http_status, body, error) = match reply {
        Ok((code, v)) => (Some(code), v, None),
        Err(e) => (None, Value::Null, Some(e)),
    };
    W3Run {
        seq,
        http_status,
        body,
        wall_ms: ceil_ms(t4.saturating_sub(t3)),
        end_us: t4,
        adapter_probe: Some(adapter_probe),
        core_probe: Some(core_probe),
        error,
    }
}

fn live_w3(case: &str, input_text: &str) -> Result<W3Case, String> {
    mark_start();
    let core = core_addr()?;
    let input: Value = serde_json::from_str(input_text).map_err(|e| e.to_string())?;
    let warm = post(w3_addr(), &extract_body(&json!({"text": "CR-174 warm-up"}), "mock:ok", &format!("cr174-w3-{case}-warm")), CLIENT_TIMEOUT)?;
    if !adapter_probe_ok(warm.0, &warm.1) {
        return Err(format!("w3 {case}: warm-up mock:ok failed: http {} {}", warm.0, warm.1));
    }
    let (base, base_top) = read_container()?;
    println!(
        "leak {case} baseline: VmRSS={} KiB Threads={} processes={}",
        base.rss_kib, base.threads, base.processes
    );
    print_top(&base_top);
    let mut c = W3Case {
        base,
        ..W3Case::default()
    };
    for seq in 1..=W3_RUNS {
        let r = w3_one(case, &input, seq, core);
        c.runs += 1;
        c.wall_max_ms = c.wall_max_ms.max(r.wall_ms);
        if let Some(p) = &r.adapter_probe {
            c.probe_adapter_max_ms = c.probe_adapter_max_ms.max(p.wall_ms);
        }
        if let Some(p) = &r.core_probe {
            c.probe_core_max_ms = c.probe_core_max_ms.max(p.wall_ms);
        }
        let v = w3_run_violations(&r);
        if !v.is_empty() || seq % 50 == 0 || seq == 1 {
            println!(
                "w3 {case} run {seq}: wall {} ms, adapter probe {:?} ms, core probe {:?} ms, {}",
                r.wall_ms,
                r.adapter_probe.as_ref().map(|p| p.wall_ms),
                r.core_probe.as_ref().map(|p| p.wall_ms),
                if v.is_empty() { "ok".to_string() } else { v.join("; ") }
            );
        }
        c.violations.extend(v);
    }
    let runs_end = clock().now();
    let offsets = leak_reading_offsets();
    let mut counts = Vec::with_capacity(offsets.len());
    for (i, at) in offsets.iter().enumerate() {
        if let Some(wait) = at.checked_sub(clock().now().saturating_sub(runs_end)) {
            thread::sleep(wait);
        }
        let (n, top) = if i == 0 {
            let (r, top) = read_container()?;
            c.after = r;
            (r.processes, top)
        } else {
            top_container()?
        };
        println!("leak {case} t+{}s: processes={n}", at.as_secs());
        print_top(&top);
        if i == 0 {
            println!(
                "leak {case} after {}s settle: VmRSS={} KiB Threads={} processes={}",
                LEAK_SETTLE.as_secs(),
                c.after.rss_kib,
                c.after.threads,
                c.after.processes
            );
        }
        counts.push(n);
    }
    if let Some(&last) = counts.last() {
        c.after.processes = last;
    }
    let sv = settle_process_violations(base.processes, &counts);
    println!(
        "leak {case} process readings {:?} (baseline {}, after.processes {}): {}",
        counts,
        base.processes,
        c.after.processes,
        if sv.is_empty() { "settle rule ok".to_string() } else { sv.join("; ") }
    );
    c.violations.extend(sv);
    let pair: Vec<_> = (0..2)
        .map(|i| {
            let body = extract_body(&json!({"text": "CR-174 permit"}), "mock:ok", &format!("cr174-w3-{case}-permit-{i}"));
            thread::spawn(move || post(w3_addr(), &body, CLIENT_TIMEOUT))
        })
        .collect();
    let mut replies = Vec::new();
    for h in pair {
        match h.join() {
            Ok(Ok(r)) => replies.push(r),
            Ok(Err(e)) => c.violations.push(format!("permit: {e}")),
            Err(_) => c.violations.push("permit: thread panicked".into()),
        }
    }
    let pv = permit_violations(&replies);
    println!("permit {case}: {}", if pv.is_empty() { "ok (2 x ok, queue_ms 0, no busy)".to_string() } else { pv.join("; ") });
    c.violations.extend(pv);
    println!(
        "w3 {case}: runs={} wall_max_ms={} probe_adapter_max_ms={} probe_core_max_ms={} violations={}",
        c.runs,
        c.wall_max_ms,
        c.probe_adapter_max_ms,
        c.probe_core_max_ms,
        c.all_violations(case).len()
    );
    Ok(c)
}

/// When all three parts are in, renders the summary, prints it, and writes
/// it to `CR174_U302B_DIR` only if the whole run passed. `Err` if the
/// combined run fails (wall cap) or the summary cannot be rendered.
fn finish_if_complete() -> Result<(), String> {
    let p = parts().lock().map_err(|_| "parts lock poisoned")?;
    let (Some(start), Some(w2), Some(delay), Some(hang)) = (p.start_us, &p.w2, &p.delay, &p.hang) else {
        return Ok(());
    };
    let s = Summary {
        w2: w2.clone(),
        delay: delay.clone(),
        hang: hang.clone(),
        wall_ms: now_us().saturating_sub(start) / 1_000,
    };
    println!("w2w3 wall_ms={} (cap {WALL_CAP_MS})", s.wall_ms);
    let v = s.violations();
    for line in &v {
        println!("violation: {line}");
    }
    let commit = std::env::var("CR174_COMMIT").unwrap_or_default();
    let digests = parse_digests(&std::env::var("CR174_IMAGE_DIGESTS").unwrap_or_default());
    match s.render(commit.trim(), &digests) {
        Ok(text) => {
            println!("{SUMMARY_FILE}:\n{text}");
            if let Ok(dir) = std::env::var("CR174_U302B_DIR") {
                if s.pass() {
                    std::fs::create_dir_all(&dir).map_err(|e| format!("{dir}: {e}"))?;
                    let path = std::path::Path::new(&dir).join(SUMMARY_FILE);
                    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
                    println!("wrote {}", path.display());
                } else {
                    println!("not written: the run failed");
                }
            }
        }
        Err(e) => {
            if std::env::var("CR174_U302B_DIR").is_ok() {
                return Err(format!("summary not rendered: {e:?} (set CR174_COMMIT and CR174_IMAGE_DIGESTS)"));
            }
            println!("summary not rendered: {e:?}");
        }
    }
    if v.is_empty() {
        Ok(())
    } else {
        Err(format!("w2w3 run fails: {} violations", v.len()))
    }
}

fn store(f: impl FnOnce(&mut Parts)) -> Result<(), String> {
    let mut p = parts().lock().map_err(|_| "parts lock poisoned")?;
    f(&mut p);
    Ok(())
}

#[test]
#[ignore = "needs a running compose.test.yml stack with the scratch W3 adapter; see latency/ai/w2w3.rs"]
fn w2w3_live_1_w2_overhead() -> Result<(), String> {
    let s = live_w2()?;
    let v = w2_violations(&s);
    store(|p| p.w2 = Some(s))?;
    finish_if_complete()?;
    if v.is_empty() {
        Ok(())
    } else {
        Err(v.join("; "))
    }
}

#[test]
#[ignore = "needs a running compose.test.yml stack with the scratch W3 adapter; see latency/ai/w2w3.rs"]
fn w2w3_live_2_w3_delay_30s() -> Result<(), String> {
    let c = live_w3("delay", DELAY_INPUT)?;
    let v = c.all_violations("w3 delay");
    store(|p| p.delay = Some(c))?;
    finish_if_complete()?;
    if v.is_empty() {
        Ok(())
    } else {
        Err(v.join("; "))
    }
}

#[test]
#[ignore = "needs a running compose.test.yml stack with the scratch W3 adapter; see latency/ai/w2w3.rs"]
fn w2w3_live_3_w3_hang() -> Result<(), String> {
    let c = live_w3("hang", HANG_INPUT)?;
    let v = c.all_violations("w3 hang");
    store(|p| p.hang = Some(c))?;
    finish_if_complete()?;
    if v.is_empty() {
        Ok(())
    } else {
        Err(v.join("; "))
    }
}

