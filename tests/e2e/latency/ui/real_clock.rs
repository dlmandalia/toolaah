//! Real-clock driver for the U3.02c flows on the PC stack (CR-173, CR-181,
//! CR-186).
//!
//! [`RealClockDriver`] makes the same core requests the UI makes
//! (`tests/e2e/ui/lib/api.mjs`) and feeds [`RunInput`] unchanged:
//!
//! - Save: per sample, one throwaway trade is created untimed
//!   (`POST /v1/trades`, the `createTrade` fixture body, premium varied),
//!   then one `PATCH /v1/trades/{id}` with `If-Match: <version>`, a fresh
//!   `Idempotency-Key`, `X-Source: ui` and `X-Actor: ui` is timed.
//! - Dashboard: one `GET /v1/dashboard` per sample, timed.
//! - Re-allot: per sample, one more throwaway trade is created and saved
//!   (untimed, its own keys), and the six G7 points of that save's
//!   re-allot are passed on as they come. The throwaway trade is one silver
//!   peti ([`SILVER_PETI_QTY_E4`], 30 kg), so a re-allot needs free silver
//!   bars on the stack: `tests/site/seed.sql` seeds none, and
//!   `evidence/CR-186/run.sh` seeds them (CR-184 / D-664).
//!
//! Save and dashboard are client-side times, request sent to full response
//! read (connect included, loopback), in µs: the stack records no M35 save
//! t2 -> t6 points, so this is the fallback (`evidence/CR-173/defects.md`).
//! A sample counts only on a 200. A timeout or any other failure is an
//! incomplete attempt with its reason; it is never retried and no attempt
//! is added.
//!
//! Re-allot is product-triggered (CR-185): a trade create and a trade edit
//! each write their own `reallot` outbox row in the save transaction and
//! wake the worker. The driver only reads `metric_latency` `path =
//! 'reallot'` rows through the port ([`StackCore`]) and writes nothing to
//! the DB. Those rows have no trade or version column, so the driver runs
//! one re-allot at a time and tells rows apart by a multiset difference
//! ([`new_rows`]) against a baseline read just before the write. Each
//! attempt, in order:
//!
//! 1. baseline A, then the untimed `POST /v1/trades`;
//! 2. the create-row wait: poll every [`REALLOT_POLL`], for up to
//!    [`REALLOT_TIMEOUT`], until a row not in A appears; [`create_from_rows`]
//!    wants exactly one, `ok` (the create's own re-allot, which takes the
//!    trade's bar);
//! 3. `GET /v1/trades/{id}`, which must be 200 with `reallot_state` `DONE`:
//!    an applied re-allot bumps `trade.version`, so the POST's version is
//!    stale and the PATCH's `If-Match` is the GET's version;
//! 4. baseline B, then the untimed `PATCH /v1/trades/{id}`;
//! 5. the same wait against B; [`sample_from_rows`] maps the difference to
//!    the points or an error, nothing estimated, repaired or retried.
//!
//! Without the create-row wait the create's row could land after baseline
//! B and be taken for the PATCH's. Two guards stop the run as
//! [`Unsupported`]: no row at the first sample (the product wrote the
//! outbox row, so the stack did not pick it up, e.g. core on the
//! `FakeClock`), and a PATCH `t_commit` not after the previous valid
//! sample's (core's clock does not move with real time). A DB that cannot
//! be reached or read is `Unsupported` too. The DB is `addrs::db_addr()`
//! (`TOOLAAH_REPLAY_DB_ADDR`) as `toolaah_app`, password from
//! `tests/.secrets/pg_app_password`.
//!
//! Every stack call goes through [`CorePort`] and every time read of the
//! driver through [`Timer`]. Neither the driver nor the port calls
//! `/v1/test/clock` or sets or moves a fake clock.

use std::fmt;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use super::reallot_db::{ReallotDb, ReallotRow};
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
/// One silver peti as a wire qty: 30 kg at 1e-4 kg, silver `package_qty`
/// in `contracts/sql/0001_unit_commodity.sql`. `Qty.value` in
/// `contracts/openapi/core-v1.yaml` is a string i64 at 1e-4 of the base
/// unit, so `"30"` would be 0.003 kg (CR-184 / D-664).
pub const SILVER_PETI_QTY_E4: &str = "300000";
/// Wait for a sample's `metric_latency` re-allot row: above the 3 s hard
/// cap plus the worker's 1 s recheck (`holding::RECHECK`), so a slow
/// re-allot is measured and failed by the gate instead of being cut off.
pub const REALLOT_TIMEOUT: Duration = Duration::from_secs(10);
/// Poll interval of the `metric_latency` select while waiting for a row.
pub const REALLOT_POLL: Duration = Duration::from_millis(25);
/// Timeout of the DB connect (pool acquire).
pub const DB_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Where what the stack cannot measure is written up.
pub const DEFECTS: &str = "evidence/CR-181/defects.md";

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
    pub why: String,
}

impl Unsupported {
    /// Re-allot: the DB cannot be connected to, or `metric_latency` cannot
    /// be read. The driver only reads; it writes nothing to the DB.
    pub fn reallot_db(err: &str) -> Self {
        Self {
            flow: Flow::Reallot,
            why: format!("the driver cannot read metric_latency: {err}"),
        }
    }

    /// Re-allot: the first sample's product-written `reallot` outbox row
    /// (CR-185) gave no `metric_latency` row; `trigger` names the write,
    /// the trade create or the save.
    pub fn reallot_no_pickup(trigger: &str) -> Self {
        Self {
            flow: Flow::Reallot,
            why: format!(
                "the stack picked up no product-triggered re-allot: no metric_latency reallot row \
                 after {trigger} own reallot outbox row within {REALLOT_TIMEOUT:?} at the first \
                 sample (the write enqueues it and wakes the worker, CR-185; without \
                 TOOLAAH_TEST_REAL_CLOCK=1 core runs on the FakeClock)"
            ),
        }
    }

    /// Re-allot: `t_commit` did not advance past the previous valid sample's.
    pub fn reallot_clock_frozen(prev_us: u64, t_commit_us: u64) -> Self {
        Self {
            flow: Flow::Reallot,
            why: format!(
                "t_commit {t_commit_us} us is not after the previous sample's {prev_us} us: \
                 core's clock does not move with real time, so the points are not a real-clock \
                 measurement"
            ),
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
    /// One HTTP request to core: create counterparty, create trade, get
    /// trade, patch trade (save) or get dashboard.
    fn send(&mut self, req: &Request) -> Result<Response, HttpError>;
    /// A baseline: every `metric_latency` `path = 'reallot'` row now.
    fn reallot_rows(&mut self) -> Result<Vec<ReallotRow>, ReallotError>;
    /// Polls the rows every [`REALLOT_POLL`] until one not in `before`
    /// appears or [`REALLOT_TIMEOUT`] passes; the rows after the wait.
    fn reallot_wait(&mut self, before: &[ReallotRow]) -> Result<Vec<ReallotRow>, ReallotError>;
    /// The six G7 points of re-allot sample `seq`'s save: waits against
    /// `before`, the baseline read just before its PATCH, then applies
    /// [`sample_from_rows`].
    fn reallot_points(
        &mut self,
        seq: usize,
        before: &[ReallotRow],
    ) -> Result<ReallotPoints, ReallotError>;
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

impl HttpCore {
    pub fn send(&self, req: &Request) -> Result<Response, HttpError> {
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
}

/// The real port: core over [`HttpCore`], re-allot points from the stack's
/// Postgres. The DB is connected on the first re-allot call.
#[derive(Debug)]
pub struct StackCore {
    pub http: HttpCore,
    db_addr: SocketAddr,
    password_file: PathBuf,
    db: Option<ReallotDb>,
    /// `t_commit` of the last sample that passed the row rules.
    prev_t_commit: Option<u64>,
}

impl StackCore {
    pub fn new(http: HttpCore, db_addr: SocketAddr, password_file: PathBuf) -> Self {
        Self {
            http,
            db_addr,
            password_file,
            db: None,
            prev_t_commit: None,
        }
    }

    fn db(&mut self) -> Result<&ReallotDb, ReallotError> {
        if self.db.is_none() {
            let db = ReallotDb::connect(self.db_addr, &self.password_file, DB_CONNECT_TIMEOUT)
                .map_err(|e| ReallotError::Unsupported(Unsupported::reallot_db(&e)))?;
            self.db = Some(db);
        }
        self.db
            .as_ref()
            .ok_or_else(|| ReallotError::Unsupported(Unsupported::reallot_db("no pool")))
    }
}

impl CorePort for StackCore {
    fn send(&mut self, req: &Request) -> Result<Response, HttpError> {
        self.http.send(req)
    }

    fn reallot_rows(&mut self) -> Result<Vec<ReallotRow>, ReallotError> {
        self.db()?
            .reallot_rows()
            .map_err(|e| ReallotError::Unsupported(Unsupported::reallot_db(&e)))
    }

    /// Reads only; the product wrote the `reallot` outbox row (CR-185).
    fn reallot_wait(&mut self, before: &[ReallotRow]) -> Result<Vec<ReallotRow>, ReallotError> {
        let wait = Stopwatch::new();
        loop {
            let after = self.reallot_rows()?;
            if !new_rows(before, &after).is_empty() || wait.now() >= REALLOT_TIMEOUT {
                return Ok(after);
            }
            std::thread::sleep(REALLOT_POLL);
        }
    }

    /// Only PATCH samples move the `t_commit` guard. Never touches core's
    /// clock.
    fn reallot_points(
        &mut self,
        seq: usize,
        before: &[ReallotRow],
    ) -> Result<ReallotPoints, ReallotError> {
        let after = self.reallot_wait(before)?;
        let points = sample_from_rows(before, &after, self.prev_t_commit, seq)?;
        self.prev_t_commit = Some(points.t_commit_us);
        Ok(points)
    }
}

/// Names the trade create's own `reallot` outbox row in [`Unsupported`].
const CREATE_TRIGGER: &str = "the trade create's";
/// Names the save's own `reallot` outbox row in [`Unsupported`].
const SAVE_TRIGGER: &str = "the save's";

/// The create step of re-allot attempt `seq`, from the rows read before
/// its `POST /v1/trades` and after the create-row wait. Exactly one new
/// `ok` row (the create's own re-allot) passes. No new row is
/// [`Unsupported`] at seq 0 and a failed attempt after; more than one new
/// row, or a row whose outcome is not `ok`, is a failed attempt.
pub fn create_from_rows(
    before: &[ReallotRow],
    after: &[ReallotRow],
    seq: usize,
) -> Result<(), ReallotError> {
    match new_rows(before, after).as_slice() {
        [] if seq == 0 => Err(ReallotError::Unsupported(Unsupported::reallot_no_pickup(
            CREATE_TRIGGER,
        ))),
        [] => Err(ReallotError::Failed(format!(
            "create: no metric_latency reallot row within {REALLOT_TIMEOUT:?}"
        ))),
        [row] if row.outcome == "ok" => Ok(()),
        [row] => Err(ReallotError::Failed(format!(
            "create: reallot row outcome {} (want ok)",
            row.outcome
        ))),
        many => Err(ReallotError::Failed(format!(
            "create: {} new reallot rows (want 1)",
            many.len()
        ))),
    }
}

/// The rows of `after` not in `before`, as a multiset difference: a row
/// equal to one old row is new only when `after` holds it more often.
pub fn new_rows<'a>(before: &[ReallotRow], after: &'a [ReallotRow]) -> Vec<&'a ReallotRow> {
    let mut old: Vec<&ReallotRow> = before.iter().collect();
    after
        .iter()
        .filter(|r| match old.iter().position(|b| b == r) {
            Some(i) => {
                old.swap_remove(i);
                false
            }
            None => true,
        })
        .collect()
}

/// Re-allot sample `seq` from the `metric_latency` re-allot rows read
/// before its PATCH and after the wait. Exactly one new `ok` row with
/// six non-null, non-negative points gives those points unchanged (points
/// that go backwards included, for `evaluate` to fail); anything else is a
/// failed sample, except no row at seq 0 or a `t_commit` not after
/// `prev_t_commit`, which are [`Unsupported`].
pub fn sample_from_rows(
    before: &[ReallotRow],
    after: &[ReallotRow],
    prev_t_commit: Option<u64>,
    seq: usize,
) -> Result<ReallotPoints, ReallotError> {
    let fresh = new_rows(before, after);
    let row = match fresh.as_slice() {
        [] if seq == 0 => {
            return Err(ReallotError::Unsupported(Unsupported::reallot_no_pickup(
                SAVE_TRIGGER,
            )));
        }
        [] => {
            return Err(ReallotError::Failed(format!(
                "no metric_latency reallot row within {REALLOT_TIMEOUT:?}"
            )));
        }
        [row] => *row,
        many => {
            return Err(ReallotError::Failed(format!(
                "{} new reallot rows; cannot tell which is this sample's",
                many.len()
            )));
        }
    };
    if row.outcome != "ok" {
        return Err(ReallotError::Failed(format!(
            "reallot row outcome {} (want ok)",
            row.outcome
        )));
    }
    let named = row.points();
    let nulls: Vec<&str> = named
        .iter()
        .filter(|(_, v)| v.is_none())
        .map(|(n, _)| *n)
        .collect();
    if !nulls.is_empty() {
        let mut why = format!("reallot row has null {}", nulls.join(", "));
        if row.t_commit.is_none() {
            why += "; t_commit null: the save's stamp was not in core's STAMPS book \
                    (120 s / 4,096 entries)";
        }
        return Err(ReallotError::Failed(why));
    }
    let negative: Vec<String> = named
        .iter()
        .filter_map(|(n, v)| v.filter(|x| *x < 0).map(|x| format!("{n} {x}")))
        .collect();
    if !negative.is_empty() {
        return Err(ReallotError::Failed(format!(
            "reallot row has negative {}",
            negative.join(", ")
        )));
    }
    let us = |v: Option<i64>| v.and_then(|x| u64::try_from(x).ok()).unwrap_or_default();
    let points = ReallotPoints {
        t_commit_us: us(row.t_commit),
        t_pickup_us: us(row.t_pickup),
        t_solve0_us: us(row.t_solve0),
        t_solve1_us: us(row.t_solve1),
        t_alloc_commit_us: us(row.t_alloc_commit),
        t_visible_us: us(row.t_visible),
    };
    if let Some(prev) = prev_t_commit
        && points.t_commit_us <= prev
    {
        return Err(ReallotError::Unsupported(
            Unsupported::reallot_clock_frozen(prev, points.t_commit_us),
        ));
    }
    Ok(points)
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
        "qty": { "value": SILVER_PETI_QTY_E4, "unit_code": "kg" },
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

/// `GET /v1/trades/{id}`: the untimed re-read of a re-allot trade's
/// version and `reallot_state` before its PATCH.
pub fn trade_request(trade_id: &str) -> Request {
    Request {
        method: "GET",
        path: format!("/v1/trades/{trade_id}"),
        headers: ui_get_headers(),
        body: None,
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
        let reallot = self.reallot(counterparty_id);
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

    /// `cfg.n` re-allot attempts; a failed one is incomplete with its
    /// reason, an [`Unsupported`] one stops the flow.
    fn reallot(&mut self, counterparty_id: i64) -> Result<FlowRun<ReallotPoints>, Unsupported> {
        let mut run = FlowRun::new(Flow::Reallot);
        for seq in 0..self.cfg.n {
            run.attempts += 1;
            match self.reallot_attempt(counterparty_id, seq) {
                Ok(points) => run.samples.push(points),
                Err(ReallotError::Failed(why)) => run.miss(seq, why),
                Err(ReallotError::Unsupported(u)) => return Err(u),
            }
        }
        Ok(run)
    }

    /// One re-allot attempt, untimed: baseline, create, create-row wait,
    /// `GET` the trade, baseline, PATCH with the GET's version, then the
    /// points of that save's re-allot. A step that fails sends nothing
    /// after it.
    fn reallot_attempt(
        &mut self,
        counterparty_id: i64,
        seq: usize,
    ) -> Result<ReallotPoints, ReallotError> {
        let setup = |e: String| ReallotError::Failed(format!("setup: {e}"));
        let before_create = self.port.reallot_rows()?;
        let create = create_trade_request(&self.key("reallot-trade", seq), counterparty_id, seq);
        let (id, _) = expect_json(self.port.send(&create), 201, "POST /v1/trades")
            .and_then(|v| trade_id_version(&v))
            .map_err(setup)?;
        let after_create = self.port.reallot_wait(&before_create)?;
        create_from_rows(&before_create, &after_create, seq)?;
        let version = self.reallot_version(&id).map_err(ReallotError::Failed)?;
        let before_save = self.port.reallot_rows()?;
        let patch = patch_request(&self.key("reallot-save", seq), &id, &version, seq);
        expect_json(self.port.send(&patch), 200, "PATCH /v1/trades/{id}").map_err(setup)?;
        self.port.reallot_points(seq, &before_save)
    }

    /// The version of trade `id` once its create's re-allot is `DONE`: the
    /// re-allot bumps `trade.version`, so the POST's is stale.
    fn reallot_version(&mut self, id: &str) -> Result<String, String> {
        const WHAT: &str = "GET /v1/trades/{id}";
        let v = expect_json(self.port.send(&trade_request(id)), 200, WHAT)?;
        if v["reallot_state"] != "DONE" {
            return Err(format!(
                "{WHAT}: reallot_state {} (want DONE)",
                v["reallot_state"]
            ));
        }
        json_text(&v, "version")
            .ok_or_else(|| format!("{WHAT} body has no version: {}", snippet(&v.to_string())))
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
    match (json_text(v, "id"), json_text(v, "version")) {
        (Some(id), Some(version)) => Ok((id, version)),
        _ => Err(format!(
            "POST /v1/trades body lacks id/version: {}",
            snippet(&v.to_string())
        )),
    }
}

/// Field `k` of `v` as text: a number, or a non-empty string.
fn json_text(v: &Value, k: &str) -> Option<String> {
    match &v[k] {
        Value::Number(n) => Some(n.to_string()),
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        _ => None,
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
