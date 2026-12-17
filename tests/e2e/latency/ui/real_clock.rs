//! Real-clock driver for the U3.02c flows on the PC stack (CR-173).
//!
//! [`RealClockDriver`] makes the same core requests the UI makes
//! (`tests/e2e/ui/lib/api.mjs`) and feeds [`RunInput`] unchanged:
//!
//! - Save: per sample, one throwaway trade is created untimed
//!   (`POST /v1/trades`, the `createTrade` fixture body, premium varied),
//!   then one `PATCH /v1/trades/{id}` with `If-Match: <version>`, a fresh
//!   `Idempotency-Key`, `X-Source: ui` and `X-Actor: ui` is timed.
//! - Dashboard: one `GET /v1/dashboard` per sample, timed.
//! - Re-allot: the six G7 points of one re-allot per sample, from the port,
//!   passed on as they come.
//!
//! Save and dashboard are client-side times, request sent to full response
//! read (connect included, loopback), in µs: the stack records no M35 save
//! t2 -> t6 points, so this is the fallback (`evidence/CR-173/defects.md`).
//! A sample counts only on a 200. A timeout or any other failure is an
//! incomplete attempt with its reason; it is never retried and no attempt
//! is added. The real port's re-allot is [`Unsupported`]: no product code
//! records the G7 points.
//!
//! Every stack call goes through [`CorePort`] and every time read through
//! [`Timer`]. The driver never calls `/v1/test/clock` and never sets or
//! moves a fake clock.

use std::fmt;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use super::{Flow, MIN_SAMPLES, ReallotPoints, RunInput};
use crate::replay::http::{HttpError, MAX_BODY, Response, parse_response};
use crate::replay::timing::Stopwatch;

/// Attempts per flow (03-w3 §3, §5: n >= 200). No top-up.
pub const SAMPLE_N: usize = MIN_SAMPLES as usize;
/// Per-request timeout of a save: above the 1.5 s hard cap, so a slow save
/// is measured and failed by the gate instead of being cut off here.
pub const SAVE_TIMEOUT: Duration = Duration::from_secs(5);
/// Per-request timeout of a dashboard open: above the 3 s hard cap.
pub const DASHBOARD_TIMEOUT: Duration = Duration::from_secs(10);
/// Timeout of an untimed setup request (counterparty, throwaway trade).
pub const SETUP_TIMEOUT: Duration = Duration::from_secs(10);
/// `commodity.id` of silver (first row of `contracts/sql/0001_unit_commodity.sql`).
pub const SILVER_ID: i64 = 1;
/// Where the missing stack points are written up.
pub const DEFECTS: &str = "evidence/CR-173/defects.md";

/// One request to core, built by the driver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: &'static str,
    /// Path with query, e.g. `/v1/dashboard`.
    pub path: String,
    /// Extra headers, in send order.
    pub headers: Vec<(&'static str, String)>,
    /// JSON body text.
    pub body: Option<String>,
    /// Connect, write and read timeout.
    pub timeout: Duration,
}

impl Request {
    /// Value of header `name` (case-insensitive), if set.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// A flow the stack cannot measure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unsupported {
    pub flow: Flow,
    /// What the stack is missing.
    pub why: &'static str,
}

impl Unsupported {
    /// Re-allot: no G7 points are recorded on the stack.
    pub fn reallot() -> Self {
        Self {
            flow: Flow::Reallot,
            why: "the stack records none of the G7 points t_commit, t_pickup, t_solve0, \
                  t_solve1, t_alloc_commit, t_visible (no product caller of Metrics::latency)",
        }
    }
}

impl fmt::Display for Unsupported {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Unsupported({:?}): {}; see {DEFECTS}",
            self.flow, self.why
        )
    }
}

/// Why one re-allot sample has no points.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReallotError {
    /// The stack cannot give the points at all; stops the run.
    Unsupported(Unsupported),
    /// This sample failed; counted as incomplete.
    Failed(String),
}

/// Every stack call the driver makes.
pub trait CorePort {
    /// One HTTP request to core: create counterparty, create trade, patch
    /// trade (save) or get dashboard.
    fn send(&mut self, req: &Request) -> Result<Response, HttpError>;
    /// The six G7 points of re-allot sample `seq`.
    fn reallot_points(&mut self, seq: usize) -> Result<ReallotPoints, ReallotError>;
}

/// The only time source of the driver.
pub trait Timer {
    /// Monotonic reading.
    fn now(&self) -> Duration;
    /// Wall time in µs since the epoch, for unique ids only.
    fn wall_micros(&self) -> i64;
}

impl Timer for Stopwatch {
    fn now(&self) -> Duration {
        Stopwatch::now(self)
    }

    fn wall_micros(&self) -> i64 {
        Stopwatch::wall_micros(self)
    }
}

/// Core over loopback HTTP, one request per connection.
#[derive(Debug, Clone, Copy)]
pub struct HttpCore {
    pub addr: SocketAddr,
}

impl CorePort for HttpCore {
    fn send(&mut self, req: &Request) -> Result<Response, HttpError> {
        let mut stream = TcpStream::connect_timeout(&self.addr, req.timeout)?;
        stream.set_read_timeout(Some(req.timeout))?;
        stream.set_write_timeout(Some(req.timeout))?;
        stream.set_nodelay(true)?;
        stream.write_all(&write_request(req, &self.addr.to_string()))?;
        stream.flush()?;
        let mut raw = Vec::new();
        stream
            .take((MAX_BODY + 64 * 1024) as u64)
            .read_to_end(&mut raw)?;
        parse_response(&raw)
    }

    fn reallot_points(&mut self, _seq: usize) -> Result<ReallotPoints, ReallotError> {
        Err(ReallotError::Unsupported(Unsupported::reallot()))
    }
}

/// The bytes of `req` on the wire: request line, `Host`, `Connection:
/// close`, the request's headers, then `Content-Type` and `Content-Length`
/// when it has a body.
pub fn write_request(req: &Request, host: &str) -> Vec<u8> {
    let mut head = format!(
        "{} {} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n",
        req.method, req.path
    );
    for (k, v) in &req.headers {
        head += &format!("{k}: {v}\r\n");
    }
    let body = req.body.as_deref().unwrap_or("");
    if req.body.is_some() {
        head += &format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        );
    }
    head += "\r\n";
    let mut out = head.into_bytes();
    out.extend_from_slice(body.as_bytes());
    out
}

/// Headers the UI sends on a GET (`api.mjs` `call`).
pub fn ui_get_headers() -> Vec<(&'static str, String)> {
    vec![
        ("Accept", "application/json".into()),
        ("X-Source", "ui".into()),
        ("X-Actor", "ui".into()),
    ]
}

/// Headers the UI sends on a write: the GET headers plus `Idempotency-Key`
/// and, when given, `If-Match`.
pub fn ui_write_headers(idem: &str, if_match: Option<&str>) -> Vec<(&'static str, String)> {
    let mut h = ui_get_headers();
    h.push(("Idempotency-Key", idem.to_string()));
    if let Some(v) = if_match {
        h.push(("If-Match", v.to_string()));
    }
    h
}

/// `POST /v1/parties`: the run's counterparty.
pub fn party_request(idem: &str, code: &str, legal_entity_id: i64) -> Request {
    let body = json!({
        "code": code,
        "display_name": format!("U3.02c latency {code}"),
        "legal_entity_id": legal_entity_id,
        "roles": ["client", "supplier"],
    });
    Request {
        method: "POST",
        path: "/v1/parties".into(),
        headers: ui_write_headers(idem, None),
        body: Some(body.to_string()),
        timeout: SETUP_TIMEOUT,
    }
}

/// Premium of throwaway trade `seq` at create, paise; the save adds 50.
pub fn create_premium(seq: usize) -> u64 {
    50_000 + seq as u64 * 100
}

/// `POST /v1/trades`: the `createTrade` fixture body (FIXED_MCX buy, 30 kg)
/// with `trade_type` `NORMAL`: core rejects the fixture's `standard`
/// (`crates/toolaah-trade/src/create/rules.rs`, FR-104 list).
pub fn create_trade_request(idem: &str, counterparty_id: i64, seq: usize) -> Request {
    let body = json!({
        "side": "buy",
        "pricing_type": "FIXED_MCX",
        "trade_type": "NORMAL",
        "counterparty_id": counterparty_id,
        "commodity_id": SILVER_ID,
        "qty": { "value": "300000", "unit_code": "kg" },
        "premium_paise": create_premium(seq).to_string(),
        "mcx_paise": "15016900",
        "promised_date": "2026-12-01",
    });
    Request {
        method: "POST",
        path: "/v1/trades".into(),
        headers: ui_write_headers(idem, None),
        body: Some(body.to_string()),
        timeout: SETUP_TIMEOUT,
    }
}

/// `PATCH /v1/trades/{id}`: the timed save, premium changed.
pub fn patch_request(idem: &str, trade_id: &str, version: &str, seq: usize) -> Request {
    let body = json!({ "premium_paise": (create_premium(seq) + 50).to_string() });
    Request {
        method: "PATCH",
        path: format!("/v1/trades/{trade_id}"),
        headers: ui_write_headers(idem, Some(version)),
        body: Some(body.to_string()),
        timeout: SAVE_TIMEOUT,
    }
}

/// `GET /v1/dashboard`: the timed dashboard open.
pub fn dashboard_request() -> Request {
    Request {
        method: "GET",
        path: "/v1/dashboard".into(),
        headers: ui_get_headers(),
        body: None,
        timeout: DASHBOARD_TIMEOUT,
    }
}

/// One attempt that gave no sample.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incomplete {
    pub seq: usize,
    pub reason: String,
}

/// What one flow collected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowRun<S> {
    pub flow: Flow,
    pub attempts: usize,
    pub samples: Vec<S>,
    pub incomplete: Vec<Incomplete>,
}

impl<S> FlowRun<S> {
    fn new(flow: Flow) -> Self {
        Self {
            flow,
            attempts: 0,
            samples: Vec::new(),
            incomplete: Vec::new(),
        }
    }

    fn miss(&mut self, seq: usize, reason: String) {
        self.incomplete.push(Incomplete { seq, reason });
    }
}

/// One driver run: save, dashboard, then re-allot or why it stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub counterparty_id: i64,
    pub save: FlowRun<u64>,
    pub dashboard: FlowRun<u64>,
    pub reallot: Result<FlowRun<ReallotPoints>, Unsupported>,
}

impl Run {
    /// The evaluation input: samples as collected, in collection order.
    /// An unsupported re-allot gives no re-allot samples.
    pub fn input(&self, commit: &str, image_digests: Vec<String>) -> RunInput {
        RunInput {
            commit: commit.to_string(),
            image_digests,
            save_us: self.save.samples.clone(),
            reallot: self
                .reallot
                .as_ref()
                .map(|r| r.samples.clone())
                .unwrap_or_default(),
            dashboard_us: self.dashboard.samples.clone(),
        }
    }
}

/// Setup failed before any flow ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupError(pub String);

impl fmt::Display for SetupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "setup failed: {}", self.0)
    }
}

/// Run knobs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    /// Attempts per flow.
    pub n: usize,
    /// `PartyCreate.legal_entity_id` of the run's counterparty.
    pub legal_entity_id: i64,
}

/// Distinguishes drivers built in the same process and microsecond.
static INSTANCES: AtomicU64 = AtomicU64::new(0);

/// Real-clock driver for the three U3.02c flows.
#[derive(Debug)]
pub struct RealClockDriver<P, T> {
    port: P,
    timer: T,
    cfg: Config,
    nonce: String,
}

impl<P: CorePort, T: Timer> RealClockDriver<P, T> {
    pub fn new(port: P, timer: T, cfg: Config) -> Self {
        let instance = INSTANCES.fetch_add(1, Ordering::Relaxed);
        let nonce = format!(
            "{:X}P{:X}I{instance:X}",
            timer.wall_micros(),
            std::process::id()
        );
        Self {
            port,
            timer,
            cfg,
            nonce,
        }
    }

    pub fn port(&self) -> &P {
        &self.port
    }

    /// An `Idempotency-Key` new for every request and every run.
    fn key(&self, what: &str, seq: usize) -> String {
        format!("u302c-{}-{what}-{seq}", self.nonce)
    }

    /// Save, dashboard, re-allot, `cfg.n` attempts each. Fails only when
    /// the counterparty cannot be created.
    pub fn run(&mut self) -> Result<Run, SetupError> {
        let counterparty_id = self.counterparty()?;
        let save = self.save(counterparty_id);
        let dashboard = self.dashboard();
        let reallot = self.reallot();
        Ok(Run {
            counterparty_id,
            save,
            dashboard,
            reallot,
        })
    }

    fn counterparty(&mut self) -> Result<i64, SetupError> {
        let code = format!("U302C-{}", self.nonce);
        let req = party_request(&self.key("party", 0), &code, self.cfg.legal_entity_id);
        let v = expect_json(self.port.send(&req), 201, "POST /v1/parties").map_err(SetupError)?;
        v["id"]
            .as_i64()
            .ok_or_else(|| SetupError(format!("POST /v1/parties body has no integer id: {v}")))
    }

    fn save(&mut self, counterparty_id: i64) -> FlowRun<u64> {
        let mut run = FlowRun::new(Flow::Save);
        for seq in 0..self.cfg.n {
            run.attempts += 1;
            let create = create_trade_request(&self.key("trade", seq), counterparty_id, seq);
            let created = expect_json(self.port.send(&create), 201, "POST /v1/trades")
                .and_then(|v| trade_id_version(&v));
            let (id, version) = match created {
                Ok(t) => t,
                Err(e) => {
                    run.miss(seq, format!("setup: {e}"));
                    continue;
                }
            };
            let patch = patch_request(&self.key("save", seq), &id, &version, seq);
            match self.timed(&patch) {
                (us, Ok(r)) if r.status == 200 => run.samples.push(us),
                (_, res) => run.miss(seq, failure("PATCH /v1/trades/{id}", res)),
            }
        }
        run
    }

    fn dashboard(&mut self) -> FlowRun<u64> {
        let mut run = FlowRun::new(Flow::Dashboard);
        let req = dashboard_request();
        for seq in 0..self.cfg.n {
            run.attempts += 1;
            match self.timed(&req) {
                (us, Ok(r)) if r.status == 200 => run.samples.push(us),
                (_, res) => run.miss(seq, failure("GET /v1/dashboard", res)),
            }
        }
        run
    }

    fn reallot(&mut self) -> Result<FlowRun<ReallotPoints>, Unsupported> {
        let mut run = FlowRun::new(Flow::Reallot);
        for seq in 0..self.cfg.n {
            run.attempts += 1;
            match self.port.reallot_points(seq) {
                Ok(points) => run.samples.push(points),
                Err(ReallotError::Failed(why)) => run.miss(seq, why),
                Err(ReallotError::Unsupported(u)) => return Err(u),
            }
        }
        Ok(run)
    }

    /// Sends `req`, timing request sent to full response read, in µs.
    fn timed(&mut self, req: &Request) -> (u64, Result<Response, HttpError>) {
        let start = self.timer.now();
        let res = self.port.send(req);
        let us = self.timer.now().saturating_sub(start).as_micros();
        (u64::try_from(us).unwrap_or(u64::MAX), res)
    }
}

/// Reason text of a failed timed request.
fn failure(what: &str, res: Result<Response, HttpError>) -> String {
    match res {
        Ok(r) => format!("{what}: status {}: {}", r.status, body_text(&r)),
        Err(HttpError::Timeout) => format!("{what}: timeout"),
        Err(e) => format!("{what}: {e}"),
    }
}

/// The JSON body of a reply with status `want`.
fn expect_json(res: Result<Response, HttpError>, want: u16, what: &str) -> Result<Value, String> {
    let r = res.map_err(|e| format!("{what}: {e}"))?;
    if r.status != want {
        return Err(format!("{what}: status {}: {}", r.status, body_text(&r)));
    }
    r.json()
        .map_err(|e| format!("{what}: bad body ({e}): {}", snippet(&r.text())))
}

/// `id` and `version` of a created trade, as text for the path and `If-Match`.
fn trade_id_version(v: &Value) -> Result<(String, String), String> {
    let text = |k: &str| match &v[k] {
        Value::Number(n) => Some(n.to_string()),
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        _ => None,
    };
    match (text("id"), text("version")) {
        (Some(id), Some(version)) => Ok((id, version)),
        _ => Err(format!(
            "POST /v1/trades body lacks id/version: {}",
            snippet(&v.to_string())
        )),
    }
}

/// A failed reply's body for the reason text. A JSON problem loses its
/// per-request `trace_id`, so equal failures read the same.
fn body_text(r: &Response) -> String {
    match r.json() {
        Ok(Value::Object(mut o)) => {
            o.remove("trace_id");
            snippet(&Value::Object(o).to_string())
        }
        _ => snippet(&r.text()),
    }
}

fn snippet(s: &str) -> String {
    s.chars().take(200).collect()
}

/// Comma-separated image digests (`U302C_IMAGE_DIGESTS`), blanks dropped.
pub fn digest_list(s: &str) -> Vec<String> {
    s.split(',')
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(str::to_string)
        .collect()
}
