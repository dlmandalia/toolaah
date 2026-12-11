//! U2.13 (M29): live smoke of the adapter chain on the PC (04-lld/02-w2-wiring.md §5).
//! Talks HTTP/1.1 from the host to the adapter's `POST /v1/extract` at the host-reachable
//! `[ai_adapter] url` of ops/smoke/ai-chain.toml when that file exists, else
//! `http://localhost:8080` (ADR-014). Prints `SKIP U2.13 ai-chain smoke:` and passes when
//! `GET /healthz` gives no 200 within 2 s (CI). Never opens a secret file; the adapter reads
//! its own keys.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use toolaah_clock::{Clock, Mono, SystemClock};

const LUNA: &str = "openai:gpt-6-luna";
const HAIKU: &str = "claude:haiku";
const LOCAL: &str = "local";
const CHAIN: [&str; 3] = [LUNA, HAIKU, LOCAL];
const CLOUD_WINDOW_MS: i64 = 5450;
const TASK_MS: i64 = 20_000;
const RESERVE_MS: i64 = 2150;
const OVERHEAD_MS: i64 = 50;
const CLIENT_MS: i64 = 200;
const PROMPT_VER: &str = "v1";
const SCHEMA_VER: &str = "v1";

/// Loopback port held while a live test runs, so tests in parallel processes (nextest)
/// never share the adapter's permits. The OS frees it when the process ends.
const RUN_LOCK: &str = "127.0.0.1:47213";

/// Adapter URL when ops/smoke/ai-chain.toml is absent or names none.
const DEFAULT_URL: &str = "http://localhost:8080";

/// Adapter address from the smoke config, `host:port`, and the held run lock.
struct Adapter {
    authority: String,
    clock: SystemClock,
    _lock: std::net::TcpListener,
}

/// One `/v1/extract` call and its result.
struct Call {
    case: &'static str,
    cloud_window_ms: i64,
    local_deadline_ms: i64,
    resp: Value,
    wall_ms: i64,
}

fn skip(reason: &str) {
    println!("SKIP U2.13 ai-chain smoke: {reason}");
}

/// Reads `[ai_adapter] url` from ops/smoke/ai-chain.toml as plain text, else [`DEFAULT_URL`].
fn smoke_url() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("ops/smoke/ai-chain.toml");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return DEFAULT_URL.to_string();
    };
    let mut section = "";
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            section = line;
        } else if section == "[ai_adapter]"
            && let Some((key, val)) = line.split_once('=')
            && key.trim() == "url"
        {
            return val.trim().trim_matches('"').to_string();
        }
    }
    DEFAULT_URL.to_string()
}

/// Connects when the adapter's `/healthz` answers 200 within 2 s.
async fn adapter() -> Option<Adapter> {
    let url = smoke_url();
    let Some(authority) = url.strip_prefix("http://").map(|a| a.trim_end_matches('/')) else {
        skip(&format!("{url} is not http://"));
        return None;
    };
    let clock = SystemClock::new();
    let authority = authority.to_string();
    match tokio::time::timeout(Duration::from_secs(2), get(&authority, "/healthz")).await {
        Ok(Ok((200, _))) => Some(Adapter {
            authority,
            _lock: run_lock(&clock).await,
            clock,
        }),
        Ok(Ok((status, _))) => {
            skip(&format!("GET {url}/healthz gave {status}"));
            None
        }
        Ok(Err(e)) => {
            skip(&format!("GET {url}/healthz failed: {e}"));
            None
        }
        Err(_) => {
            skip(&format!("GET {url}/healthz gave no answer within 2 s"));
            None
        }
    }
}

/// Waits up to 180 s for the run lock.
async fn run_lock(clock: &SystemClock) -> std::net::TcpListener {
    for _ in 0..900 {
        if let Ok(l) = std::net::TcpListener::bind(RUN_LOCK) {
            return l;
        }
        let deadline = clock.monotonic().as_duration() + Duration::from_millis(200);
        clock.sleep_until(Mono::from_duration(deadline)).await;
    }
    panic!("run lock {RUN_LOCK} still held after 180 s");
}

async fn get(authority: &str, path: &str) -> Result<(u16, Vec<u8>), String> {
    send(authority, "GET", path, None).await
}

impl Adapter {
    fn now_ms(&self) -> i64 {
        i64::try_from(self.clock.monotonic().as_duration().as_millis()).unwrap_or(i64::MAX)
    }

    async fn wait_ms(&self, ms: u64) {
        let now = self.clock.monotonic().as_duration();
        let deadline = Mono::from_duration(now + Duration::from_millis(ms));
        self.clock.sleep_until(deadline).await;
    }

    /// Posts one extract request; panics on a non-200 or non-JSON answer.
    async fn extract(&self, case: &'static str, req: Value) -> Call {
        let cloud_window_ms = req["cloud_window_ms"].as_i64().unwrap_or(0);
        let local_deadline_ms = req["local_deadline_ms"].as_i64().unwrap_or(0);
        let start = self.now_ms();
        let (status, body) = match send(&self.authority, "POST", "/v1/extract", Some(&req)).await {
            Ok(r) => r,
            Err(e) => panic!("case {case}: POST /v1/extract failed: {e}"),
        };
        let wall_ms = self.now_ms() - start;
        assert_eq!(status, 200, "case {case}: POST /v1/extract gave {status}");
        let resp: Value = match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(e) => panic!("case {case}: response is not JSON: {e}"),
        };
        println!(
            "call case={case} job={} claim_key={} attempt_id={} status={} provider={} model={} latency_ms={} queue_ms={} attempts={}",
            req["job"].as_str().unwrap_or(""),
            req["claim_key"].as_str().unwrap_or(""),
            req["attempt_id"],
            resp["status"].as_str().unwrap_or(""),
            resp["provider"].as_str().unwrap_or(""),
            resp["model"].as_str().unwrap_or(""),
            resp["latency_ms"],
            resp["queue_ms"],
            attempts_text(&resp)
        );
        Call {
            case,
            cloud_window_ms,
            local_deadline_ms,
            resp,
            wall_ms,
        }
    }
}

/// One HTTP/1.1 request with `Connection: close`; returns status and body.
async fn send(
    authority: &str,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<(u16, Vec<u8>), String> {
    let mut stream = TcpStream::connect(authority)
        .await
        .map_err(|e| format!("connect {authority}: {e}"))?;
    let payload = body.map(Value::to_string).unwrap_or_default();
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\nAccept: application/json\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        payload.len()
    );
    stream
        .write_all(head.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    stream
        .write_all(payload.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .await
        .map_err(|e| e.to_string())?;
    parse_response(&raw)
}

fn parse_response(raw: &[u8]) -> Result<(u16, Vec<u8>), String> {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("no HTTP header end")?;
    let (head, rest) = raw.split_at(split);
    let body = rest.get(4..).unwrap_or_default();
    let head = String::from_utf8_lossy(head);
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or("no HTTP status line")?;
    let chunked = head.lines().any(|l| {
        let l = l.to_ascii_lowercase();
        l.starts_with("transfer-encoding:") && l.contains("chunked")
    });
    if chunked {
        Ok((status, dechunk(body)?))
    } else {
        Ok((status, body.to_vec()))
    }
}

fn dechunk(mut body: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let eol = body
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or("bad chunk size line")?;
        let (size_line, rest) = body.split_at(eol);
        let size_text = String::from_utf8_lossy(size_line);
        let size_hex = size_text.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_hex, 16).map_err(|e| e.to_string())?;
        let rest = rest.get(2..).ok_or("bad chunk")?;
        if size == 0 {
            return Ok(out);
        }
        out.extend_from_slice(rest.get(..size).ok_or("short chunk")?);
        body = rest.get(size + 2..).ok_or("short chunk end")?;
    }
}

/// Fixed synthetic input per job; no customer data.
fn input(job: &str) -> Value {
    match job {
        "wa_intent" => json!({ "text": "SMOKE 1 PETI 100000" }),
        "doc_extract" => json!({ "text": "SMOKE INVOICE 0001 ITEM PETI QTY 1 RATE 100000" }),
        _ => json!({ "text": "SMOKE ALLOTMENT 0001 PETI 1 LOT A" }),
    }
}

fn default_chain() -> Value {
    json!([
        { "provider": LUNA, "cap_ms": 3000 },
        { "provider": HAIKU, "cap_ms": null },
        { "provider": LOCAL, "cap_ms": null }
    ])
}

fn request(
    job: &str,
    chain: Value,
    claim_key: &str,
    attempt_id: i64,
    cloud_window_ms: i64,
    local_deadline_ms: i64,
) -> Value {
    json!({
        "job": job,
        "prompt_ver": PROMPT_VER,
        "schema_ver": SCHEMA_VER,
        "input": input(job),
        "ctx": {},
        "chain": chain,
        "claim_key": claim_key,
        "attempt_id": attempt_id,
        "cloud_window_ms": cloud_window_ms,
        "local_deadline_ms": local_deadline_ms
    })
}

/// `min(12000, task_deadline - now - 2150)` with `task_deadline = case start + 20 s`.
fn local_deadline(a: &Adapter, case_start: i64) -> i64 {
    let left = case_start + TASK_MS - a.now_ms() - RESERVE_MS;
    left.clamp(0, 12_000)
}

fn attempts(resp: &Value) -> Vec<(String, String, i64)> {
    resp["attempts"]
        .as_array()
        .map(|list| {
            list.iter()
                .map(|a| {
                    (
                        a["provider"].as_str().unwrap_or("").to_string(),
                        a["outcome"].as_str().unwrap_or("").to_string(),
                        a["ms"].as_i64().unwrap_or(-1),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

fn attempts_text(resp: &Value) -> String {
    attempts(resp)
        .iter()
        .map(|(p, o, ms)| format!("{p}:{o}:{ms}"))
        .collect::<Vec<_>>()
        .join("|")
}

fn is_cloud(provider: &str) -> bool {
    provider != LOCAL
}

fn unique_key(a: &Adapter, case: &str, n: u32) -> String {
    format!(
        "smoke:u2.13:rs:{case}:{n}:{}",
        a.clock.now_utc().unix_micros()
    )
}

/// Case (a) checks: `ok`, non-null json, no `mock`, attempts an in-order prefix of the chain.
fn check_default(call: &Call) {
    let c = call.case;
    assert_eq!(call.resp["status"], "ok", "case {c}: status");
    assert!(!call.resp["json"].is_null(), "case {c}: json is null");
    assert_ne!(call.resp["provider"], "mock", "case {c}: provider is mock");
    let list = attempts(&call.resp);
    assert!(!list.is_empty(), "case {c}: no attempts");
    assert!(list.len() <= CHAIN.len(), "case {c}: too many attempts");
    for ((p, _, _), want) in list.iter().zip(CHAIN) {
        assert_eq!(p, want, "case {c}: attempts out of chain order");
    }
}

/// Req 6 timing checks on one response.
fn check_timing(call: &Call) {
    let c = call.case;
    let list = attempts(&call.resp);
    let cloud: i64 = list
        .iter()
        .filter(|(p, o, _)| is_cloud(p) && o != "skipped")
        .map(|(_, _, ms)| *ms)
        .sum();
    assert!(
        cloud <= call.cloud_window_ms + OVERHEAD_MS,
        "case {c}: cloud ms {cloud} over window {}",
        call.cloud_window_ms
    );
    let s1 = list
        .iter()
        .find(|(p, _, _)| p == LUNA)
        .map_or(0, |(_, _, ms)| *ms);
    assert!(s1 <= 3000 + OVERHEAD_MS, "case {c}: luna ms {s1} over 3050");
    if list.iter().any(|(p, o, _)| p == HAIKU && o != "skipped") {
        assert!(
            call.cloud_window_ms - s1 >= 1000,
            "case {c}: haiku ran with {} ms left",
            call.cloud_window_ms - s1
        );
    }
    for (_, _, ms) in list.iter().filter(|(p, o, _)| p == LOCAL && o != "skipped") {
        assert!(
            *ms <= call.local_deadline_ms + OVERHEAD_MS,
            "case {c}: local ms {ms} over deadline {}",
            call.local_deadline_ms
        );
    }
    let cap = call.cloud_window_ms + call.local_deadline_ms + CLIENT_MS;
    assert!(
        call.wall_ms <= cap,
        "case {c}: wall {} ms over {cap}",
        call.wall_ms
    );
}

async fn case_a(a: &Adapter, job: &str) -> Call {
    let start = a.now_ms();
    let key = unique_key(a, job, 1);
    let ld = local_deadline(a, start);
    let call = a
        .extract(
            "a",
            request(job, default_chain(), &key, 1, CLOUD_WINDOW_MS, ld),
        )
        .await;
    check_default(&call);
    call
}

async fn case_b(a: &Adapter) -> Call {
    let start = a.now_ms();
    let key = unique_key(a, "b", 1);
    let chain = json!([
        { "provider": LUNA, "cap_ms": 1 },
        { "provider": HAIKU, "cap_ms": null },
        { "provider": LOCAL, "cap_ms": null }
    ]);
    let ld = local_deadline(a, start);
    let call = a
        .extract(
            "b",
            request("wa_intent", chain, &key, 1, CLOUD_WINDOW_MS, ld),
        )
        .await;
    let list = attempts(&call.resp);
    let first: Vec<(&str, &str)> = list
        .iter()
        .take(2)
        .map(|(p, o, _)| (p.as_str(), o.as_str()))
        .collect();
    assert_eq!(
        first,
        vec![(LUNA, "timeout"), (HAIKU, "ok")],
        "case b: attempts {}",
        attempts_text(&call.resp)
    );
    call
}

async fn case_c(a: &Adapter) -> Call {
    let start = a.now_ms();
    let key = unique_key(a, "c", 1);
    let ld = local_deadline(a, start);
    let call = a
        .extract("c", request("wa_intent", default_chain(), &key, 1, 500, ld))
        .await;
    let list = attempts(&call.resp);
    let got: Vec<(&str, &str)> = list
        .iter()
        .map(|(p, o, _)| (p.as_str(), o.as_str()))
        .collect();
    assert_eq!(
        got,
        vec![(LUNA, "skipped"), (HAIKU, "skipped"), (LOCAL, "ok")],
        "case c: attempts {}",
        attempts_text(&call.resp)
    );
    call
}

async fn case_d(a: &Adapter) -> Vec<Call> {
    let start = a.now_ms();
    let ld = local_deadline(a, start);
    let r1 = request(
        "wa_intent",
        default_chain(),
        &unique_key(a, "d", 1),
        1,
        CLOUD_WINDOW_MS,
        ld,
    );
    let r2 = request(
        "wa_intent",
        default_chain(),
        &unique_key(a, "d", 2),
        1,
        CLOUD_WINDOW_MS,
        ld,
    );
    let r3 = request(
        "wa_intent",
        default_chain(),
        &unique_key(a, "d", 3),
        1,
        1500,
        ld,
    );
    let third = async {
        a.wait_ms(100).await;
        a.extract("d", r3).await
    };
    let (c1, c2, c3) = tokio::join!(a.extract("d", r1), a.extract("d", r2), third);
    assert!(
        attempts(&c3.resp)
            .iter()
            .any(|(p, o, _)| is_cloud(p) && o == "busy"),
        "case d: 3rd call has no busy cloud attempt: {}",
        attempts_text(&c3.resp)
    );
    vec![c1, c2, c3]
}

async fn case_e(a: &Adapter) -> Vec<Call> {
    let start = a.now_ms();
    let chain = json!([{ "provider": LOCAL, "cap_ms": null }]);
    let r1 = request(
        "wa_intent",
        chain.clone(),
        &unique_key(a, "e", 1),
        1,
        0,
        local_deadline(a, start),
    );
    let r2 = request("wa_intent", chain, &unique_key(a, "e", 2), 1, 0, 1500);
    let second = async {
        a.wait_ms(100).await;
        a.extract("e", r2).await
    };
    let (c1, c2) = tokio::join!(a.extract("e", r1), second);
    assert!(
        attempts(&c2.resp)
            .iter()
            .any(|(p, o, _)| p == LOCAL && o == "busy"),
        "case e: 2nd call local not busy: {}",
        attempts_text(&c2.resp)
    );
    vec![c1, c2]
}

async fn case_f(a: &Adapter) -> Vec<Call> {
    let key = unique_key(a, "f", 1);
    let start = a.now_ms();
    let r2 = request(
        "wa_intent",
        default_chain(),
        &key,
        2,
        CLOUD_WINDOW_MS,
        local_deadline(a, start),
    );
    let c1 = a.extract("f", r2).await;
    check_timing(&c1);
    let r1 = request(
        "wa_intent",
        default_chain(),
        &key,
        1,
        CLOUD_WINDOW_MS,
        local_deadline(a, start),
    );
    let c2 = a.extract("f", r1).await;
    assert!(
        attempts(&c2.resp).iter().any(|(_, o, _)| o == "fenced"),
        "case f: no fenced attempt: {}",
        attempts_text(&c2.resp)
    );
    assert_ne!(c2.resp["status"], "ok", "case f: fenced call gave ok");
    vec![c1, c2]
}

#[tokio::test]
async fn at_fr_13_a_default_chain_order() {
    let Some(a) = adapter().await else { return };
    case_a(&a, "wa_intent").await;
}

#[tokio::test]
async fn at_fr_120_a_luna_fail_falls_to_haiku() {
    let Some(a) = adapter().await else { return };
    let call = case_b(&a).await;
    check_timing(&call);
}

#[tokio::test]
async fn at_nfr_1_a_cloud_window_and_local_deadline() {
    let Some(a) = adapter().await else { return };
    for job in ["wa_intent", "doc_extract", "allot_extract"] {
        let call = case_a(&a, job).await;
        check_timing(&call);
    }
    let call = case_c(&a).await;
    check_timing(&call);
}

/// Runs one case on its own task, so a failing case still lets the later ones run.
/// Prints `PASS <case>` or `FAIL <case>` (the panic message is printed above it).
async fn guarded<F, Fut>(a: &Arc<Adapter>, case: &str, failed: &mut Vec<String>, f: F)
where
    F: FnOnce(Arc<Adapter>) -> Fut,
    Fut: Future<Output = ()> + Send + 'static,
{
    if tokio::spawn(f(Arc::clone(a))).await.is_ok() {
        println!("PASS {case}");
    } else {
        println!("FAIL {case}");
        failed.push(case.to_string());
    }
}

#[tokio::test]
async fn ai_chain_smoke_on_pc_gpt_6_luna_claude_h_smoke() {
    let Some(a) = adapter().await else { return };
    let a = Arc::new(a);
    let start = a.now_ms();
    let mut failed = Vec::new();
    for job in ["wa_intent", "doc_extract", "allot_extract"] {
        guarded(&a, "a", &mut failed, move |a| async move {
            check_timing(&case_a(&a, job).await);
        })
        .await;
    }
    guarded(&a, "d", &mut failed, |a| async move {
        case_d(&a).await.iter().for_each(check_timing);
    })
    .await;
    guarded(&a, "e", &mut failed, |a| async move {
        case_e(&a).await.iter().for_each(check_timing);
    })
    .await;
    guarded(&a, "f", &mut failed, |a| async move {
        case_f(&a).await;
    })
    .await;
    let run_ms = a.now_ms() - start;
    assert!(run_ms <= 180_000, "whole run {run_ms} ms over 180 s");
    assert!(failed.is_empty(), "failed cases: {}", failed.join(", "));
}
