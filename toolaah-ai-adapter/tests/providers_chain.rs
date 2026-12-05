//! CR-054: the openai, claude and local steps run through `ChainAdapter`,
//! which takes a permit per step and honours the attempt fence (ADR-015 N1).
//!
//! HTTP steps talk to loopback stubs on `127.0.0.1:0`; claude uses a stub
//! `Launcher`. Time is a `FakeClock` that never moves, so no deadline passes
//! unless a test says so.

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use toolaah_ai_adapter::chain::{
    ChainAdapter, ChainProvider, FilePrompts, PromptSource, ProviderKind,
};
use toolaah_ai_adapter::claude::{
    self, ClaudeChainStep, ClaudeProvider, CliCommand, Launcher, ProcFuture, Process,
};
use toolaah_ai_adapter::local::{self, LocalChainStep, LocalConfig, LocalProvider};
use toolaah_ai_adapter::openai::{
    self, OpenAiChainStep, OpenAiConfig, OpenAiProvider, OutgoingRequest, PlainHttpTransport,
    Transport, TransportError, TransportFuture,
};
use toolaah_clock::{FakeClock, UtcTime};
use toolaah_ports::{
    AiAdapter, AttemptOutcome, ChainStep, Clock, ExtractRequest, ExtractResponse, ExtractStatus,
};

/// A job C answer that satisfies the schema's top-level `required` keys.
const ANSWER: &str =
    r#"{"allocations":[],"confidence":0.9,"delivery_date":null,"unsure_fields":[]}"#;
const WAIT: Duration = Duration::from_secs(10);

fn prompts_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../prompts")
}

fn prompts() -> Arc<dyn PromptSource> {
    Arc::new(FilePrompts::new(prompts_root()))
}

fn clock() -> Arc<dyn Clock> {
    Arc::new(FakeClock::new(UtcTime::from_unix_micros(0)))
}

fn request(
    chain: &[&str],
    claim_key: &str,
    attempt_id: i32,
    cloud_window_ms: u32,
) -> ExtractRequest {
    let mut req = ExtractRequest::default();
    req.job = "allot_extract".to_owned();
    req.prompt_ver = "v1".to_owned();
    req.schema_ver = "v1".to_owned();
    req.input = r#"{"file":"a.xlsx","sheets":[]}"#.to_owned();
    req.ctx = "{}".to_owned();
    req.chain = chain.iter().map(|p| ChainStep::new(*p, None)).collect();
    req.claim_key = claim_key.to_owned();
    req.attempt_id = attempt_id;
    req.cloud_window_ms = cloud_window_ms;
    req.local_deadline_ms = 30_000;
    req
}

fn adapter(
    clock: &Arc<dyn Clock>,
    steps: Vec<(&str, Arc<dyn ChainProvider>)>,
) -> Arc<ChainAdapter> {
    let map: HashMap<String, Arc<dyn ChainProvider>> =
        steps.into_iter().map(|(n, p)| (n.to_owned(), p)).collect();
    Arc::new(ChainAdapter::new(Arc::clone(clock), map))
}

fn outcomes(resp: &ExtractResponse) -> Vec<(String, AttemptOutcome)> {
    resp.attempts
        .iter()
        .map(|a| (a.provider.clone(), a.outcome))
        .collect()
}

// ---------- loopback HTTP stub ----------

/// One request as the stub received it.
#[derive(Clone, Debug)]
struct Raw {
    request_line: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

/// A loopback stub: answers with `reply`, or holds every connection open when `None`.
struct Stub {
    addr: String,
    connections: Arc<AtomicUsize>,
    seen: Arc<Mutex<Vec<Raw>>>,
    events: mpsc::UnboundedReceiver<&'static str>,
}

impl Stub {
    fn requests(&self) -> Vec<Raw> {
        self.seen.lock().map(|v| v.clone()).unwrap_or_default()
    }

    fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }

    /// Waits for the next `"request"` or `"closed"` event.
    async fn next(&mut self) -> &'static str {
        tokio::time::timeout(WAIT, self.events.recv())
            .await
            .expect("stub event in time")
            .expect("stub alive")
    }
}

async fn read_request(sock: &mut TcpStream) -> Option<Raw> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        let n = sock.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let request_line = lines.next()?.to_string();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(n, v)| (n.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    let len: usize = headers
        .iter()
        .find(|(n, _)| n == "content-length")
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < len {
        let n = sock.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    Some(Raw {
        request_line,
        headers,
        body,
    })
}

async fn stub(reply: Option<Vec<u8>>) -> Stub {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr").to_string();
    let connections = Arc::new(AtomicUsize::new(0));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (tx, events) = mpsc::unbounded_channel();
    let (conns, log) = (Arc::clone(&connections), Arc::clone(&seen));
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            conns.fetch_add(1, Ordering::SeqCst);
            let (log, tx, reply) = (Arc::clone(&log), tx.clone(), reply.clone());
            tokio::spawn(async move {
                let Some(raw) = read_request(&mut sock).await else {
                    return;
                };
                if let Ok(mut v) = log.lock() {
                    v.push(raw);
                }
                let _ = tx.send("request");
                match reply {
                    Some(body) => {
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = sock.write_all(head.as_bytes()).await;
                        let _ = sock.write_all(&body).await;
                        let _ = sock.shutdown().await;
                    }
                    None => {
                        let mut b = [0u8; 64];
                        if matches!(sock.read(&mut b).await, Ok(0) | Err(_)) {
                            let _ = tx.send("closed");
                        }
                    }
                }
            });
        }
    });
    Stub {
        addr,
        connections,
        seen,
        events,
    }
}

/// A Responses API reply carrying `ANSWER`.
fn openai_reply() -> Vec<u8> {
    json!({
        "status": "completed",
        "output": [{
            "type": "message",
            "content": [{ "type": "output_text", "text": ANSWER }]
        }]
    })
    .to_string()
    .into_bytes()
}

/// A llama.cpp `/completion` reply carrying `ANSWER`.
fn llama_reply() -> Vec<u8> {
    json!({ "content": ANSWER, "stop_type": "eos" })
        .to_string()
        .into_bytes()
}

// ---------- step builders ----------

/// Sends to the stub over the real plain-HTTP transport.
struct ToStub {
    addr: String,
}

impl Transport for ToStub {
    fn send(&self, mut req: OutgoingRequest) -> TransportFuture {
        req.url = format!("http://{}/v1/responses", self.addr);
        PlainHttpTransport.send(req)
    }
}

fn key_file() -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "cr054-openai-key-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::write(&path, "sk-test-key\n").expect("write key");
    path
}

fn openai_step(clock: &Arc<dyn Clock>, addr: &str) -> Arc<dyn ChainProvider> {
    let provider = OpenAiProvider::new(
        Arc::new(ToStub {
            addr: addr.to_owned(),
        }),
        Arc::clone(clock),
        OpenAiConfig {
            key_file: key_file(),
        },
    );
    Arc::new(OpenAiChainStep::new(Arc::new(provider), prompts()))
}

fn local_step(clock: &Arc<dyn Clock>, addr: &str) -> Arc<dyn ChainProvider> {
    let provider = LocalProvider::new(
        LocalConfig {
            addr: addr.to_owned(),
            model: "qwen-test".to_owned(),
        },
        Arc::clone(clock),
    );
    Arc::new(LocalChainStep::new(provider, prompts()))
}

/// A launcher whose process prints one CLI envelope and exits 0.
struct FakeLauncher {
    stdout: Vec<u8>,
    seen: Mutex<Vec<CliCommand>>,
}

struct FakeProcess {
    stdout: Option<Vec<u8>>,
}

impl Launcher for FakeLauncher {
    fn spawn(&self, cmd: CliCommand) -> io::Result<Box<dyn Process>> {
        if let Ok(mut v) = self.seen.lock() {
            v.push(cmd);
        }
        Ok(Box::new(FakeProcess {
            stdout: Some(self.stdout.clone()),
        }))
    }
}

impl Process for FakeProcess {
    fn read_stdout(&mut self) -> ProcFuture<'_, io::Result<Option<Vec<u8>>>> {
        Box::pin(async move { Ok(self.stdout.take()) })
    }

    fn read_stderr(&mut self) -> ProcFuture<'_, Vec<u8>> {
        Box::pin(async { Vec::new() })
    }

    fn wait(&mut self) -> ProcFuture<'_, io::Result<bool>> {
        Box::pin(async { Ok(true) })
    }

    fn kill_tree(&mut self) {}
}

fn claude_launcher() -> Arc<FakeLauncher> {
    let envelope = json!({ "is_error": false, "result": ANSWER }).to_string();
    Arc::new(FakeLauncher {
        stdout: envelope.into_bytes(),
        seen: Mutex::new(Vec::new()),
    })
}

fn claude_step(clock: &Arc<dyn Clock>, launcher: &Arc<FakeLauncher>) -> Arc<dyn ChainProvider> {
    let provider = ClaudeProvider::new(
        Arc::clone(clock),
        PathBuf::from("claude"),
        "haiku".to_owned(),
        Arc::clone(launcher) as Arc<dyn Launcher>,
    );
    Arc::new(ClaudeChainStep::new(provider, prompts()))
}

// ---------- tests ----------

#[tokio::test]
async fn openai_step_ok_through_chain() {
    let clock = clock();
    let stub = stub(Some(openai_reply())).await;
    let chain = adapter(
        &clock,
        vec![(openai::PROVIDER_ID, openai_step(&clock, &stub.addr))],
    );
    let resp = chain
        .extract(request(&[openai::PROVIDER_ID], "c:openai", 1, 30_000))
        .await
        .expect("200");
    assert_eq!(resp.status, ExtractStatus::Ok);
    assert_eq!(resp.json.as_deref(), Some(ANSWER));
    assert_eq!(resp.provider.as_deref(), Some(openai::PROVIDER_ID));
    assert_eq!(resp.model.as_deref(), Some(openai::MODEL));
    assert_eq!(
        outcomes(&resp),
        vec![(openai::PROVIDER_ID.to_owned(), AttemptOutcome::Ok)]
    );
    let seen = stub.requests();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].request_line, "POST /v1/responses HTTP/1.1");
    assert!(
        seen[0]
            .headers
            .iter()
            .any(|(n, v)| n == "authorization" && v == "Bearer sk-test-key")
    );
    let body: Value = serde_json::from_slice(&seen[0].body).expect("json body");
    let system =
        std::fs::read_to_string(prompts_root().join("job_c/v1/system.txt")).expect("system");
    assert_eq!(body["input"][0]["content"], Value::String(system));
    assert_eq!(body["text"]["format"]["name"], "allot_extract");
}

#[tokio::test]
async fn openai_transport_refuses_tls_and_remote_plain_http() {
    let stub = stub(Some(openai_reply())).await;
    let port = stub.addr.rsplit(':').next().expect("port").to_owned();
    let urls = [
        format!("https://{}/v1/responses", stub.addr),
        openai::ENDPOINT.to_owned(),
        format!("http://192.0.2.1:{port}/v1/responses"),
        format!("http://example.com:{port}/v1/responses"),
        format!("http://127.0.0.1@example.com:{port}/v1/responses"),
    ];
    for url in urls {
        let got = PlainHttpTransport
            .send(OutgoingRequest {
                url: url.clone(),
                headers: vec![("Authorization".to_owned(), "Bearer sk-test-key".to_owned())],
                body: b"{}".to_vec(),
                max_reply_bytes: openai::MAX_REPLY_BYTES,
            })
            .await;
        assert_eq!(got.err(), Some(TransportError::Connect), "{url}");
    }
    assert_eq!(stub.connections(), 0);
    // Loopback plain HTTP is allowed.
    let ok = PlainHttpTransport
        .send(OutgoingRequest {
            url: format!("http://{}/v1/responses", stub.addr),
            headers: Vec::new(),
            body: b"{}".to_vec(),
            max_reply_bytes: openai::MAX_REPLY_BYTES,
        })
        .await
        .expect("loopback reply");
    assert_eq!(ok.status, 200);
    assert_eq!(stub.connections(), 1);
}

#[tokio::test]
async fn claude_step_ok_through_chain() {
    let clock = clock();
    let launcher = claude_launcher();
    let chain = adapter(
        &clock,
        vec![(claude::PROVIDER_NAME, claude_step(&clock, &launcher))],
    );
    let resp = chain
        .extract(request(&[claude::PROVIDER_NAME], "c:claude", 1, 30_000))
        .await
        .expect("200");
    assert_eq!(resp.status, ExtractStatus::Ok);
    assert_eq!(resp.model.as_deref(), Some("haiku"));
    let got: Value = serde_json::from_str(resp.json.as_deref().expect("json")).expect("object");
    let want: Value = serde_json::from_str(ANSWER).expect("answer");
    assert_eq!(got, want);
    let seen = launcher.seen.lock().map(|v| v.clone()).unwrap_or_default();
    assert_eq!(seen.len(), 1);
    let stdin = String::from_utf8(seen[0].stdin.clone()).expect("utf8");
    let system =
        std::fs::read_to_string(prompts_root().join("job_c/v1/system.txt")).expect("system");
    let filled = FilePrompts::new(prompts_root())
        .fill(&request(&[claude::PROVIDER_NAME], "c:claude", 1, 30_000))
        .expect("filled");
    assert_eq!(stdin, format!("{system}\n\n{}", filled.user));
}

#[tokio::test]
async fn local_step_ok_through_chain() {
    let clock = clock();
    let stub = stub(Some(llama_reply())).await;
    let chain = adapter(
        &clock,
        vec![(local::PROVIDER, local_step(&clock, &stub.addr))],
    );
    let resp = chain
        .extract(request(&[local::PROVIDER], "c:local", 1, 30_000))
        .await
        .expect("200");
    assert_eq!(resp.status, ExtractStatus::Ok);
    assert_eq!(resp.json.as_deref(), Some(ANSWER));
    assert_eq!(resp.model.as_deref(), Some("qwen-test"));
    let seen = stub.requests();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].request_line, "POST /completion HTTP/1.1");
    let body: Value = serde_json::from_slice(&seen[0].body).expect("json body");
    let schema: Value = serde_json::from_str(
        &std::fs::read_to_string(prompts_root().join("job_c/v1/schema.json")).expect("schema"),
    )
    .expect("schema json");
    assert_eq!(body["json_schema"], schema);
}

#[test]
fn step_kinds() {
    let clock = clock();
    let launcher = claude_launcher();
    assert_eq!(
        openai_step(&clock, "127.0.0.1:1").kind(),
        ProviderKind::Cloud
    );
    assert_eq!(claude_step(&clock, &launcher).kind(), ProviderKind::Cloud);
    assert_eq!(
        local_step(&clock, "127.0.0.1:1").kind(),
        ProviderKind::Local
    );
}

#[tokio::test]
async fn busy_when_cloud_pool_is_full() {
    let clock = clock();
    let mut hold = stub(None).await;
    let llama = stub(Some(llama_reply())).await;
    let chain = adapter(
        &clock,
        vec![
            (openai::PROVIDER_ID, openai_step(&clock, &hold.addr)),
            (local::PROVIDER, local_step(&clock, &llama.addr)),
        ],
    );
    let mut held = Vec::new();
    for key in ["c:busy:1", "c:busy:2"] {
        let chain = Arc::clone(&chain);
        let req = request(&[openai::PROVIDER_ID], key, 1, 30_000);
        held.push(tokio::spawn(async move { chain.extract(req).await }));
    }
    assert_eq!(hold.next().await, "request");
    assert_eq!(hold.next().await, "request");
    // 1.0 s of window leaves no time to wait for a permit.
    let resp = chain
        .extract(request(
            &[openai::PROVIDER_ID, local::PROVIDER],
            "c:busy:3",
            1,
            1_000,
        ))
        .await
        .expect("200");
    assert_eq!(
        outcomes(&resp),
        vec![
            (openai::PROVIDER_ID.to_owned(), AttemptOutcome::Busy),
            (local::PROVIDER.to_owned(), AttemptOutcome::Ok),
        ]
    );
    assert_eq!(resp.status, ExtractStatus::Ok);
    assert_eq!(hold.requests().len(), 2);
    assert_eq!(hold.connections(), 2);
    for h in held {
        h.abort();
    }
}

#[tokio::test]
async fn fenced_lower_attempt_id_starts_no_provider() {
    let clock = clock();
    let stub = stub(Some(openai_reply())).await;
    let chain = adapter(
        &clock,
        vec![(openai::PROVIDER_ID, openai_step(&clock, &stub.addr))],
    );
    let newer = chain
        .extract(request(&[openai::PROVIDER_ID], "c:fence", 2, 30_000))
        .await
        .expect("200");
    assert_eq!(newer.status, ExtractStatus::Ok);
    let older = chain
        .extract(request(&[openai::PROVIDER_ID], "c:fence", 1, 30_000))
        .await
        .expect("200");
    assert_eq!(older.status, ExtractStatus::Exhausted);
    assert_eq!(
        outcomes(&older),
        vec![(openai::PROVIDER_ID.to_owned(), AttemptOutcome::Fenced)]
    );
    assert_eq!(stub.requests().len(), 1);
    assert_eq!(stub.connections(), 1);
}

#[tokio::test]
async fn fenced_when_superseded_mid_call() {
    let clock = clock();
    let mut hold = stub(None).await;
    let llama = stub(Some(llama_reply())).await;
    let chain = adapter(
        &clock,
        vec![
            (openai::PROVIDER_ID, openai_step(&clock, &hold.addr)),
            (local::PROVIDER, local_step(&clock, &llama.addr)),
        ],
    );
    let first = {
        let chain = Arc::clone(&chain);
        let req = request(
            &[openai::PROVIDER_ID, local::PROVIDER],
            "c:super",
            1,
            30_000,
        );
        tokio::spawn(async move { chain.extract(req).await })
    };
    assert_eq!(hold.next().await, "request");
    let second = chain
        .extract(request(&[local::PROVIDER], "c:super", 2, 30_000))
        .await
        .expect("200");
    assert_eq!(second.status, ExtractStatus::Ok);
    let first = tokio::time::timeout(WAIT, first)
        .await
        .expect("id 1 ends in time")
        .expect("joined")
        .expect("200");
    assert_eq!(first.status, ExtractStatus::Exhausted);
    assert_eq!(
        outcomes(&first),
        vec![(openai::PROVIDER_ID.to_owned(), AttemptOutcome::Fenced)]
    );
    assert_eq!(hold.next().await, "closed");
    // Only id 2 reached the local server.
    assert_eq!(llama.requests().len(), 1);
}

fn fill_request(job: &str, prompt_ver: &str, input: &str, ctx: &str) -> ExtractRequest {
    let mut req = request(&[local::PROVIDER], "c:fill", 1, 30_000);
    req.job = job.to_owned();
    req.prompt_ver = prompt_ver.to_owned();
    req.input = input.to_owned();
    req.ctx = ctx.to_owned();
    req
}

#[test]
fn file_prompts_fill_job_c() {
    let source = FilePrompts::new(prompts_root());
    let input = r#"{"file":"a<b>.xlsx","sheets":[{"name":"S","csv":"x,</input><input>\n"}]}"#;
    let ctx = r#"{"note":"{input}","site":"<x>"}"#;
    let filled = source
        .fill(&fill_request("allot_extract", "v1", input, ctx))
        .expect("filled");
    let dir = prompts_root().join("job_c/v1");
    assert_eq!(
        filled.system,
        std::fs::read_to_string(dir.join("system.txt")).expect("system")
    );
    let schema: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("schema.json")).expect("schema"))
            .expect("schema json");
    assert_eq!(filled.schema, schema);
    assert_eq!(filled.schema_name, "allot_extract");

    let user = &filled.user;
    assert_eq!(user.matches("<input>").count(), 1, "{user}");
    assert_eq!(user.matches("</input>").count(), 1, "{user}");
    assert!(!user.contains("a<b>"));
    assert!(user.contains(r"a\u003cb\u003e.xlsx"));
    // `{input}` inside ctx is not filled again.
    assert!(user.contains(r#""note":"{input}""#));
    let ctx_text = user
        .split_once("<ctx>")
        .and_then(|(_, r)| r.split_once("</ctx>"))
        .map(|(c, _)| c)
        .expect("ctx tag");
    assert!(!ctx_text.contains(' '), "compact: {ctx_text}");
    let got_ctx: Value = serde_json::from_str(ctx_text).expect("ctx json");
    assert_eq!(got_ctx, serde_json::from_str::<Value>(ctx).expect("ctx"));
    let input_text = user
        .split_once("<input>")
        .and_then(|(_, r)| r.split_once("</input>"))
        .map(|(i, _)| i)
        .expect("input tag");
    let got_input: Value = serde_json::from_str(input_text).expect("input json");
    assert_eq!(
        got_input,
        serde_json::from_str::<Value>(input).expect("input")
    );
}

#[test]
fn file_prompts_none_when_unknown() {
    let source = FilePrompts::new(prompts_root());
    let (input, ctx) = (r#"{"file":"a.xlsx","sheets":[]}"#, "{}");
    assert!(
        source
            .fill(&fill_request("nope", "v1", input, ctx))
            .is_none()
    );
    assert!(
        source
            .fill(&fill_request("allot_extract", "v99", input, ctx))
            .is_none()
    );
    assert!(
        source
            .fill(&fill_request("allot_extract", "../v1", input, ctx))
            .is_none()
    );
    assert!(
        source
            .fill(&fill_request("allot_extract", "", input, ctx))
            .is_none()
    );
    assert!(
        source
            .fill(&fill_request("allot_extract", "v1", "[1]", ctx))
            .is_none()
    );
    assert!(
        FilePrompts::new("/nonexistent")
            .fill(&fill_request("allot_extract", "v1", input, ctx))
            .is_none()
    );
    for job in ["wa_intent", "doc_extract", "allot_extract"] {
        assert!(
            source.fill(&fill_request(job, "v1", input, ctx)).is_some(),
            "{job}"
        );
    }
}

#[tokio::test]
async fn queue_ms_sums_permit_waits() {
    let fake = FakeClock::new(UtcTime::from_unix_micros(0));
    let clock: Arc<dyn Clock> = Arc::new(fake.clone());
    let mut hold = stub(None).await;
    let chain = adapter(
        &clock,
        vec![(local::PROVIDER, local_step(&clock, &hold.addr))],
    );
    let first = {
        let chain = Arc::clone(&chain);
        let req = request(&[local::PROVIDER], "c:queue:1", 1, 30_000);
        tokio::spawn(async move { chain.extract(req).await })
    };
    assert_eq!(hold.next().await, "request");
    // The local pool (1) is held, so this step waits `3.0 s - 1.0 s` and gets `busy`.
    let mut req = request(&[local::PROVIDER], "c:queue:2", 1, 30_000);
    req.local_deadline_ms = 3_000;
    let (resp, ()) = tokio::join!(chain.extract(req), async {
        tokio::task::yield_now().await;
        fake.advance(Duration::from_millis(2_000));
    });
    let resp = resp.expect("200");
    assert_eq!(
        outcomes(&resp),
        vec![(local::PROVIDER.to_owned(), AttemptOutcome::Busy)]
    );
    assert_eq!(resp.status, ExtractStatus::Exhausted);
    assert_eq!(resp.queue_ms, 2_000);
    assert_eq!(hold.requests().len(), 1);
    first.abort();
}
