//! Self-tests for the real-clock driver (CR-173, CR-181, CR-186). No stack:
//! every test drives [`RealClockDriver`] against [`FakeCore`], an in-memory
//! core that logs each request and re-allot row read in one ordered event
//! log and answers from a script, and [`FakeTimer`], which only moves when
//! the fake core says a request took time. The re-allot row rules are
//! tested on [`real_clock::sample_from_rows`] and
//! [`real_clock::create_from_rows`] directly, over plain rows; no DB is
//! needed.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]

use std::cell::Cell;
use std::collections::BTreeSet;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use super::real_clock::{
    self, Config, CorePort, DASHBOARD_TIMEOUT, HttpCore, REALLOT_POLL, REALLOT_TIMEOUT,
    RealClockDriver, ReallotError, Request, SAMPLE_N, SAVE_TIMEOUT, StackCore, Timer, Unsupported,
    create_from_rows, sample_from_rows,
};
use super::reallot_db::ReallotRow;
use super::{
    DASHBOARD_HARD_US, Flow, Hop, MIN_SAMPLES, REALLOT_HARD_US, ReallotPoints, Reason,
    SAVE_HARD_US, SampleError, evaluate,
};
use crate::replay::http::{HttpError, Response};

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const DIGEST: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const PARTY_ID: i64 = 42;
const LEGAL_ENTITY_ID: i64 = 3;

/// Fake µs clock shared by the fake core and the fake timer.
type Clock = Rc<Cell<u64>>;

struct FakeTimer(Clock);

impl Timer for FakeTimer {
    fn now(&self) -> Duration {
        Duration::from_micros(self.0.get())
    }

    fn wall_micros(&self) -> i64 {
        1_797_000_000_000_000
    }
}

/// What the fake core does with one request: µs it takes, and the reply.
type Answer = (u64, Result<Response, HttpError>);
/// Script for timed requests: (request, index among PATCH or dashboard
/// requests) -> answer. Setup requests always succeed.
type Script = Box<dyn FnMut(&Request, usize) -> Answer>;
/// Re-allot points per sample.
type ReallotScript = Box<dyn FnMut(usize) -> Result<ReallotPoints, ReallotError>>;
/// Rows the create-row wait of re-allot attempt `i` finds new.
type CreateScript = Box<dyn FnMut(usize) -> Vec<ReallotRow>>;
/// Reply to `GET /v1/trades/{id}` for trade `id`.
type TradeScript = Box<dyn FnMut(i64) -> Result<Response, HttpError>>;

/// One port call, in the order the driver made it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Event {
    /// `reallot_rows`: a baseline read.
    Baseline,
    /// `send`: method and path.
    Send(&'static str, String),
    /// `reallot_wait`: the create-row wait.
    Wait,
    /// `reallot_points(seq)`: the PATCH's row wait.
    Points(usize),
}

struct FakeCore {
    clock: Clock,
    requests: Vec<Request>,
    /// Every request and re-allot row call, in order.
    events: Vec<Event>,
    /// seq of every `reallot_points` call.
    reallot_calls: Vec<usize>,
    /// The fake `metric_latency` re-allot rows.
    rows: Vec<ReallotRow>,
    next_trade: i64,
    patches: usize,
    dashboards: usize,
    waits: usize,
    script: Script,
    reallot: ReallotScript,
    create: CreateScript,
    trade: TradeScript,
}

fn reply(status: u16, body: &str) -> Result<Response, HttpError> {
    Ok(Response {
        status,
        body: body.as_bytes().to_vec(),
    })
}

/// Save of PATCH i takes 1000 + i µs; dashboard i takes 5000 + i µs.
fn ok_script() -> Script {
    Box::new(|req, i| {
        if req.method == "PATCH" {
            (1_000 + i as u64, reply(200, r#"{"id":1,"version":2}"#))
        } else {
            (5_000 + i as u64, reply(200, "{}"))
        }
    })
}

/// Valid G7 points for sample `seq`, hops 10/20/30/40/50 µs.
fn points(seq: usize) -> ReallotPoints {
    let t = 1_000_000 * seq as u64;
    ReallotPoints {
        t_commit_us: t,
        t_pickup_us: t + 10,
        t_solve0_us: t + 30,
        t_solve1_us: t + 60,
        t_alloc_commit_us: t + 100,
        t_visible_us: t + 150,
    }
}

/// A trade after its create's re-allot: `version` and `reallot_state`.
fn trade_reply(id: i64, version: i64, state: &str) -> Result<Response, HttpError> {
    reply(
        200,
        &format!(r#"{{"id":{id},"version":{version},"reallot_state":"{state}"}}"#),
    )
}

impl FakeCore {
    fn new(clock: Clock, script: Script, reallot: ReallotScript) -> Self {
        Self {
            clock,
            requests: Vec::new(),
            events: Vec::new(),
            reallot_calls: Vec::new(),
            rows: Vec::new(),
            next_trade: 1_000,
            patches: 0,
            dashboards: 0,
            waits: 0,
            script,
            reallot,
            // Each create re-allot writes one ok row of its own.
            create: Box::new(|i| vec![ok_row(1_000 + i)]),
            // Version 1, as the POST: tests that pin the GET's version set
            // their own.
            trade: Box::new(|id| trade_reply(id, 1, "DONE")),
        }
    }

    fn with_create(mut self, create: CreateScript) -> Self {
        self.create = create;
        self
    }

    fn with_trade(mut self, trade: TradeScript) -> Self {
        self.trade = trade;
        self
    }

    fn ok(clock: Clock) -> Self {
        Self::new(clock, ok_script(), Box::new(|seq| Ok(points(seq))))
    }

    fn sent(&self, method: &str, prefix: &str) -> Vec<&Request> {
        self.requests
            .iter()
            .filter(|r| r.method == method && r.path.starts_with(prefix))
            .collect()
    }
}

impl CorePort for FakeCore {
    fn send(&mut self, req: &Request) -> Result<Response, HttpError> {
        self.requests.push(req.clone());
        self.events.push(Event::Send(req.method, req.path.clone()));
        match (req.method, req.path.as_str()) {
            ("POST", "/v1/parties") => reply(201, &format!(r#"{{"id":{PARTY_ID},"version":1}}"#)),
            ("POST", "/v1/trades") => {
                self.next_trade += 1;
                reply(
                    201,
                    &format!(r#"{{"id":{},"version":1,"ref":"T"}}"#, self.next_trade),
                )
            }
            ("GET", p) if p.starts_with("/v1/trades/") => {
                let id = p["/v1/trades/".len()..].parse().unwrap();
                (self.trade)(id)
            }
            _ => {
                let i = if req.method == "PATCH" {
                    self.patches += 1;
                    self.patches - 1
                } else {
                    self.dashboards += 1;
                    self.dashboards - 1
                };
                let (us, res) = (self.script)(req, i);
                self.clock.set(self.clock.get() + us);
                res
            }
        }
    }

    fn reallot_rows(&mut self) -> Result<Vec<ReallotRow>, ReallotError> {
        self.events.push(Event::Baseline);
        Ok(self.rows.clone())
    }

    fn reallot_wait(&mut self, _before: &[ReallotRow]) -> Result<Vec<ReallotRow>, ReallotError> {
        self.events.push(Event::Wait);
        let fresh = (self.create)(self.waits);
        self.waits += 1;
        self.rows.extend(fresh);
        Ok(self.rows.clone())
    }

    fn reallot_points(
        &mut self,
        seq: usize,
        _before: &[ReallotRow],
    ) -> Result<ReallotPoints, ReallotError> {
        self.events.push(Event::Points(seq));
        self.reallot_calls.push(seq);
        (self.reallot)(seq)
    }
}

/// Requests whose `Idempotency-Key` names `what` (e.g. `-save-`).
fn keyed<'a>(core: &'a FakeCore, method: &str, what: &str) -> Vec<&'a Request> {
    core.requests
        .iter()
        .filter(|r| r.method == method)
        .filter(|r| {
            r.header("Idempotency-Key")
                .is_some_and(|k| k.contains(what))
        })
        .collect()
}

fn driver(core: FakeCore, clock: Clock, n: usize) -> RealClockDriver<FakeCore, FakeTimer> {
    let cfg = Config {
        n,
        legal_entity_id: LEGAL_ENTITY_ID,
    };
    RealClockDriver::new(core, FakeTimer(clock), cfg)
}

fn clock() -> Clock {
    Rc::new(Cell::new(0))
}

#[test]
fn real_clock_sample_n_is_min_samples_and_timeouts_exceed_hard_caps() {
    assert_eq!(SAMPLE_N as u64, MIN_SAMPLES);
    assert!(SAVE_TIMEOUT.as_micros() > u128::from(SAVE_HARD_US));
    assert!(DASHBOARD_TIMEOUT.as_micros() > u128::from(DASHBOARD_HARD_US));
}

/// (a) N successful attempts give N samples per flow, each equal to the
/// fake timer's duration for that request.
#[test]
fn real_clock_a_all_ok_gives_n_samples_in_fake_timer_us() {
    let c = clock();
    let n = 7;
    let mut d = driver(FakeCore::ok(c.clone()), c, n);
    let run = d.run().unwrap();
    assert_eq!(run.counterparty_id, PARTY_ID);
    assert_eq!((run.save.attempts, run.dashboard.attempts), (n, n));
    assert_eq!(
        run.save.samples,
        (0..n as u64).map(|i| 1_000 + i).collect::<Vec<_>>()
    );
    assert_eq!(
        run.dashboard.samples,
        (0..n as u64).map(|i| 5_000 + i).collect::<Vec<_>>()
    );
    assert!(run.save.incomplete.is_empty() && run.dashboard.incomplete.is_empty());
    let reallot = run.reallot.as_ref().unwrap();
    assert_eq!(reallot.samples, (0..n).map(points).collect::<Vec<_>>());

    let report = evaluate(&run.input(COMMIT, vec![DIGEST.into()]));
    assert_eq!(report.save.stats.n, n as u64);
    assert_eq!(report.dashboard.stats.n, n as u64);
    assert_eq!(report.reallot.stats.n, n as u64);
    // Flow order: every save request before the first dashboard request,
    // every re-allot save after the last one.
    let core = d.port();
    let last_patch = core
        .requests
        .iter()
        .rposition(|r| {
            r.method == "PATCH"
                && r.header("Idempotency-Key").unwrap().contains("-save-")
                && !r.header("Idempotency-Key").unwrap().contains("-reallot-")
        })
        .unwrap();
    let last_dash = core
        .requests
        .iter()
        .rposition(|r| r.path == "/v1/dashboard")
        .unwrap();
    let first_reallot = core
        .requests
        .iter()
        .position(|r| {
            r.header("Idempotency-Key")
                .is_some_and(|k| k.contains("-reallot-"))
        })
        .unwrap();
    assert!(last_dash < first_reallot);
    let first_dash = core
        .requests
        .iter()
        .position(|r| r.method == "GET")
        .unwrap();
    assert!(last_patch < first_dash);
    assert_eq!(
        core.requests
            .iter()
            .filter(|r| r.path == "/v1/parties")
            .count(),
        1
    );
}

/// (b) A timeout is incomplete for its flow and gives no sample; nothing
/// is retried and no attempt is added.
#[test]
fn real_clock_b_timeout_is_incomplete_with_no_sample() {
    let c = clock();
    let script: Script = Box::new(|req, i| match (req.method, i) {
        ("PATCH", 2) => (SAVE_TIMEOUT.as_micros() as u64, Err(HttpError::Timeout)),
        ("GET", 4) => (
            DASHBOARD_TIMEOUT.as_micros() as u64,
            Err(HttpError::Timeout),
        ),
        _ => ok_script()(req, i),
    });
    let core = FakeCore::new(c.clone(), script, Box::new(|seq| Ok(points(seq))));
    let mut d = driver(core, c, 6);
    let run = d.run().unwrap();
    assert_eq!(run.save.attempts, 6);
    assert_eq!(run.save.samples.len(), 5);
    assert!(
        !run.save
            .samples
            .contains(&(SAVE_TIMEOUT.as_micros() as u64))
    );
    assert_eq!(run.save.incomplete.len(), 1);
    assert_eq!(run.save.incomplete[0].seq, 2);
    assert!(run.save.incomplete[0].reason.contains("timeout"));
    assert_eq!(run.dashboard.samples.len(), 5);
    assert_eq!(run.dashboard.incomplete[0].seq, 4);
    assert!(run.dashboard.incomplete[0].reason.contains("timeout"));
    assert_eq!(keyed(d.port(), "PATCH", "-save-").len(), 12);
    assert_eq!(keyed(d.port(), "PATCH", "-reallot-save-").len(), 6);
    assert_eq!(d.port().sent("GET", "/v1/dashboard").len(), 6);
}

/// (c) A non-2xx reply (and a 2xx that is not 200) is incomplete.
#[test]
fn real_clock_c_non_2xx_is_incomplete() {
    let c = clock();
    let script: Script = Box::new(|req, i| match (req.method, i) {
        ("PATCH", 0) => (900, reply(409, r#"{"code":2001,"trace_id":"00ab"}"#)),
        ("PATCH", 1) => (900, reply(202, "{}")),
        ("GET", 3) => (900, reply(503, "busy")),
        _ => ok_script()(req, i),
    });
    let core = FakeCore::new(c.clone(), script, Box::new(|seq| Ok(points(seq))));
    let mut d = driver(core, c, 4);
    let run = d.run().unwrap();
    assert_eq!(run.save.samples, vec![1_002, 1_003]);
    let reasons: Vec<&str> = run
        .save
        .incomplete
        .iter()
        .map(|x| x.reason.as_str())
        .collect();
    assert_eq!(
        reasons[0],
        r#"PATCH /v1/trades/{id}: status 409: {"code":2001}"#
    );
    assert!(reasons[1].contains("status 202"), "{reasons:?}");
    assert_eq!(run.dashboard.samples, vec![5_000, 5_001, 5_002]);
    assert_eq!(run.dashboard.incomplete[0].seq, 3);
    assert!(run.dashboard.incomplete[0].reason.contains("status 503"));
}

/// A failed throwaway-trade create is an incomplete save, not a skip.
#[test]
fn real_clock_failed_trade_create_is_incomplete_save() {
    struct NoTrade(FakeCore);
    impl CorePort for NoTrade {
        fn send(&mut self, req: &Request) -> Result<Response, HttpError> {
            if req.path == "/v1/trades" {
                return reply(422, "bad");
            }
            self.0.send(req)
        }
        fn reallot_rows(&mut self) -> Result<Vec<ReallotRow>, ReallotError> {
            self.0.reallot_rows()
        }
        fn reallot_wait(&mut self, before: &[ReallotRow]) -> Result<Vec<ReallotRow>, ReallotError> {
            self.0.reallot_wait(before)
        }
        fn reallot_points(
            &mut self,
            seq: usize,
            before: &[ReallotRow],
        ) -> Result<ReallotPoints, ReallotError> {
            self.0.reallot_points(seq, before)
        }
    }
    let c = clock();
    let mut d = RealClockDriver::new(
        NoTrade(FakeCore::ok(c.clone())),
        FakeTimer(c),
        Config {
            n: 3,
            legal_entity_id: LEGAL_ENTITY_ID,
        },
    );
    let run = d.run().unwrap();
    assert_eq!(run.save.attempts, 3);
    assert!(run.save.samples.is_empty());
    assert_eq!(run.save.incomplete.len(), 3);
    assert!(
        run.save.incomplete[0]
            .reason
            .starts_with("setup: POST /v1/trades: status 422")
    );
    // The re-allot flow's create fails the same way; no row wait follows.
    let reallot = run.reallot.as_ref().unwrap();
    assert_eq!(reallot.attempts, 3);
    assert!(reallot.samples.is_empty());
    assert_eq!(reallot.incomplete.len(), 3);
    assert!(
        reallot.incomplete[0]
            .reason
            .starts_with("setup: POST /v1/trades: status 422")
    );
    assert!(d.port().0.reallot_calls.is_empty());
    assert!(!d.port().0.events.contains(&Event::Wait));
}

/// (d) A re-allot sample with a point earlier than the one before it
/// reaches `evaluate` unchanged and fails the run as NonMonotonic.
#[test]
fn real_clock_d_non_monotonic_reallot_reaches_evaluate_unchanged() {
    let bad = |seq: usize| {
        let mut p = points(seq);
        // t_solve0 before t_pickup: the snapshot hop is negative.
        p.t_solve0_us = p.t_pickup_us - 1;
        p
    };
    let c = clock();
    let core = FakeCore::new(
        c.clone(),
        ok_script(),
        Box::new(move |seq| Ok(if seq == 3 { bad(seq) } else { points(seq) })),
    );
    let mut d = driver(core, c, 5);
    let run = d.run().unwrap();
    let input = run.input(COMMIT, vec![DIGEST.into()]);
    assert_eq!(input.reallot[3], bad(3));
    assert_eq!(input.reallot.len(), 5);
    let report = evaluate(&input);
    assert!(
        report
            .reasons
            .contains(&Reason::InvalidSample(SampleError::NonMonotonic {
                index: 3,
                hop: Hop::Snapshot,
            }))
    );
    assert!(!report.reallot.pass);
    assert!(!report.pass);
}

/// (e) `Unsupported` on re-allot stops the run after one call and names
/// `Flow::Reallot`; save and dashboard were still collected.
#[test]
fn real_clock_e_unsupported_reallot_stops_run_and_names_flow() {
    let c = clock();
    let core = FakeCore::new(
        c.clone(),
        ok_script(),
        Box::new(|_| {
            Err(ReallotError::Unsupported(Unsupported::reallot_no_pickup(
                "the save's",
            )))
        }),
    );
    let mut d = driver(core, c, 4);
    let run = d.run().unwrap();
    let u = run.reallot.as_ref().unwrap_err();
    assert_eq!(u.flow, Flow::Reallot);
    assert!(u.to_string().contains(real_clock::DEFECTS));
    assert_eq!(d.port().reallot_calls.len(), 1);
    assert_eq!(run.save.samples.len(), 4);
    assert_eq!(run.dashboard.samples.len(), 4);
    let input = run.input(COMMIT, vec![DIGEST.into()]);
    assert!(input.reallot.is_empty());
    let report = evaluate(&input);
    assert!(!report.pass);
    assert!(report.reasons.contains(&Reason::TooFewSamples {
        flow: Flow::Reallot,
        n: 0
    }));
}

/// (f) Every save uses its own throwaway trade and Idempotency-Key, and
/// each PATCH carries If-Match (the created version), Idempotency-Key,
/// X-Source: ui and X-Actor: ui.
#[test]
fn real_clock_f_save_keys_and_trade_ids_unique_with_ui_headers() {
    let c = clock();
    let n = 25;
    let mut d = driver(FakeCore::ok(c.clone()), c, n);
    d.run().unwrap();
    let core = d.port();
    let patches = core.sent("PATCH", "/v1/trades/");
    assert_eq!(patches.len(), 2 * n);
    let mut keys = BTreeSet::new();
    let mut ids = BTreeSet::new();
    for p in &patches {
        assert_eq!(p.header("If-Match"), Some("1"));
        assert_eq!(p.header("X-Source"), Some("ui"));
        assert_eq!(p.header("X-Actor"), Some("ui"));
        assert!(keys.insert(p.header("Idempotency-Key").unwrap().to_string()));
        assert!(ids.insert(p.path.clone()));
        let body: serde_json::Value = serde_json::from_str(p.body.as_deref().unwrap()).unwrap();
        assert!(body["premium_paise"].is_string());
    }
    // Throwaway trades use a trade_type core accepts (FR-104: NORMAL).
    for t in core.sent("POST", "/v1/trades") {
        let body: serde_json::Value = serde_json::from_str(t.body.as_deref().unwrap()).unwrap();
        assert_eq!(body["trade_type"], "NORMAL");
    }
    // Write keys are unique across every POST and PATCH of the run.
    let all: Vec<&str> = core
        .requests
        .iter()
        .filter_map(|r| r.header("Idempotency-Key"))
        .collect();
    assert_eq!(all.len(), all.iter().collect::<BTreeSet<_>>().len());
    for g in core.sent("GET", "/v1/dashboard") {
        assert_eq!(g.header("Accept"), Some("application/json"));
        assert_eq!(g.header("X-Source"), Some("ui"));
        assert_eq!(g.header("X-Actor"), Some("ui"));
    }
}

/// (g) The request writer puts the UI headers on the wire.
#[test]
fn real_clock_g_request_writer_puts_headers_on_the_wire() {
    let req = real_clock::patch_request("key-1", "77", "4", 0);
    let bytes = real_clock::write_request(&req, "127.0.0.1:18080");
    let text = String::from_utf8(bytes).unwrap();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    let lines: Vec<&str> = head.split("\r\n").collect();
    assert_eq!(lines[0], "PATCH /v1/trades/77 HTTP/1.1");
    for want in [
        "Host: 127.0.0.1:18080",
        "Connection: close",
        "Accept: application/json",
        "X-Source: ui",
        "X-Actor: ui",
        "Idempotency-Key: key-1",
        "If-Match: 4",
        "Content-Type: application/json",
    ] {
        assert!(lines.contains(&want), "{want} missing from {lines:?}");
    }
    assert!(lines.contains(&format!("Content-Length: {}", body.len()).as_str()));
    assert_eq!(body, r#"{"premium_paise":"50050"}"#);

    let get = real_clock::write_request(&real_clock::dashboard_request(), "h");
    let text = String::from_utf8(get).unwrap();
    assert!(text.starts_with("GET /v1/dashboard HTTP/1.1\r\n"));
    assert!(text.contains("\r\nX-Source: ui\r\n") && text.contains("\r\nX-Actor: ui\r\n"));
    assert!(!text.contains("Content-Length") && text.ends_with("\r\n\r\n"));
}

/// The real port's re-allot needs the DB: a missing password file is
/// `Unsupported` naming it and the defect file, with no request sent.
#[test]
fn real_clock_stack_core_missing_password_file_is_unsupported() {
    let http = HttpCore {
        addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 9)),
    };
    let missing = std::env::temp_dir()
        .join("cr181-no-such-dir")
        .join("pg_app_password");
    let mut core = StackCore::new(http, SocketAddr::from((Ipv4Addr::LOCALHOST, 9)), missing);
    let err = core.reallot_rows().unwrap_err();
    let ReallotError::Unsupported(u) = err else {
        panic!("expected Unsupported, got {err:?}");
    };
    assert_eq!(u.flow, Flow::Reallot);
    let msg = u.to_string();
    assert!(
        msg.contains("metric_latency") && msg.contains("password file"),
        "{msg}"
    );
    assert!(msg.contains("evidence/CR-181/defects.md"), "{msg}");
}

/// The real port tries the DB: a refused connect is `Unsupported` naming
/// Postgres, not a silent `Unsupported` without trying.
#[test]
fn real_clock_stack_core_unreachable_db_is_unsupported() {
    let dir = std::env::temp_dir().join(format!("cr181-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pw: PathBuf = dir.join("pg_app_password");
    std::fs::write(&pw, "dummy\n").unwrap();
    let http = HttpCore {
        addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 9)),
    };
    let mut core = StackCore::new(http, SocketAddr::from((Ipv4Addr::LOCALHOST, 9)), pw);
    let err = core.reallot_rows().unwrap_err();
    std::fs::remove_dir_all(&dir).ok();
    let ReallotError::Unsupported(u) = err else {
        panic!("expected Unsupported, got {err:?}");
    };
    assert_eq!(u.flow, Flow::Reallot);
    assert!(u.why.contains("postgres 127.0.0.1:9"), "{}", u.why);
}

/// The row wait is above the re-allot hard cap plus the worker's 1 s
/// recheck, and the poll is at most 50 ms.
#[test]
fn real_clock_reallot_timeout_exceeds_hard_cap_and_recheck() {
    assert!(REALLOT_TIMEOUT.as_micros() > u128::from(REALLOT_HARD_US) + 1_000_000);
    assert!(REALLOT_POLL <= Duration::from_millis(50));
}

/// The re-allot flow saves one throwaway trade per attempt (one create,
/// one GET, one PATCH, its own keys), sends the PATCH with the version the
/// GET re-read, and asks the port for that save's points once per attempt.
#[test]
fn real_clock_reallot_saves_one_trade_per_attempt_and_passes_patch_version() {
    let c = clock();
    let n = 4;
    let core = FakeCore::ok(c.clone()).with_trade(Box::new(|id| trade_reply(id, id + 10, "DONE")));
    let mut d = driver(core, c, n);
    let run = d.run().unwrap();
    let core = d.port();
    let creates = keyed(core, "POST", "-reallot-trade-");
    let saves = keyed(core, "PATCH", "-reallot-save-");
    assert_eq!((creates.len(), saves.len()), (n, n));
    assert_eq!(core.reallot_calls, (0..n).collect::<Vec<_>>());
    // Save-flow trades are 1001..=n, so re-allot trade seq is 1001 + n + seq.
    let gets = core.sent("GET", "/v1/trades/");
    assert_eq!(gets.len(), n);
    for (seq, p) in saves.iter().enumerate() {
        let trade_id = 1_001 + (n + seq) as i64;
        assert_eq!(gets[seq].path, format!("/v1/trades/{trade_id}"));
        assert_eq!(gets[seq].header("X-Source"), Some("ui"));
        assert!(gets[seq].header("Idempotency-Key").is_none());
        assert_eq!(p.path, format!("/v1/trades/{trade_id}"));
        assert_eq!(
            p.header("If-Match"),
            Some((trade_id + 10).to_string().as_str())
        );
    }
    assert_eq!(
        run.reallot.unwrap().samples,
        (0..n).map(points).collect::<Vec<_>>()
    );
}

/// The events of the re-allot flow after the dashboard flow.
fn reallot_events(core: &FakeCore) -> &[Event] {
    let start = core
        .events
        .iter()
        .position(|e| *e == Event::Baseline)
        .unwrap();
    &core.events[start..]
}

/// (CR-186 a) One re-allot attempt runs baseline A, POST, create-row wait,
/// GET, baseline B, PATCH, then the PATCH's row wait, in that order.
#[test]
fn real_clock_reallot_attempt_event_order() {
    let c = clock();
    let mut d = driver(FakeCore::ok(c.clone()), c, 1);
    let run = d.run().unwrap();
    assert_eq!(run.reallot.unwrap().samples, vec![points(0)]);
    // Trade 1001 is the save flow's, 1002 the re-allot flow's.
    let trade = "/v1/trades/1002".to_string();
    assert_eq!(
        reallot_events(d.port()),
        [
            Event::Baseline,
            Event::Send("POST", "/v1/trades".into()),
            Event::Wait,
            Event::Send("GET", trade.clone()),
            Event::Baseline,
            Event::Send("PATCH", trade),
            Event::Points(0),
        ]
    );
}

/// (CR-186 b) The re-allot PATCH's If-Match is the GET's version (the
/// create's re-allot bumped it), not the POST's 1; a string version is
/// used as text. The save flow keeps the POST's version.
#[test]
fn real_clock_reallot_patch_if_match_is_get_version() {
    for (body_version, want) in [("2", "2"), (r#""7""#, "7")] {
        let c = clock();
        let core = FakeCore::ok(c.clone()).with_trade(Box::new(move |id| {
            reply(
                200,
                &format!(r#"{{"id":{id},"version":{body_version},"reallot_state":"DONE"}}"#),
            )
        }));
        let mut d = driver(core, c, 2);
        d.run().unwrap();
        let saves = keyed(d.port(), "PATCH", "-reallot-save-");
        assert_eq!(saves.len(), 2);
        for p in saves {
            assert_eq!(p.header("If-Match"), Some(want));
            assert_ne!(p.header("If-Match"), Some("1"));
        }
        let plain: Vec<&Request> = keyed(d.port(), "PATCH", "-save-")
            .into_iter()
            .filter(|p| !p.header("Idempotency-Key").unwrap().contains("-reallot-"))
            .collect();
        assert!(plain.iter().all(|p| p.header("If-Match") == Some("1")));
    }
}

/// Re-allot PATCHes sent to trade `id`.
fn patches_to(core: &FakeCore, id: i64) -> usize {
    core.sent("PATCH", &format!("/v1/trades/{id}")).len()
}

/// (CR-186 c) No create row at seq 0 stops the flow as Unsupported naming
/// the create's own outbox row; after seq 0 it is an incomplete attempt.
/// Neither sends the GET or the PATCH.
#[test]
fn real_clock_reallot_no_create_row_is_unsupported_then_incomplete() {
    let c = clock();
    let core = FakeCore::ok(c.clone()).with_create(Box::new(|_| Vec::new()));
    let mut d = driver(core, c, 3);
    let run = d.run().unwrap();
    let u = run.reallot.unwrap_err();
    assert_eq!(u.flow, Flow::Reallot);
    assert!(
        u.why.contains(
            "no metric_latency reallot row after the trade create's own reallot outbox row"
        ),
        "{}",
        u.why
    );
    assert!(keyed(d.port(), "PATCH", "-reallot-save-").is_empty());
    assert!(d.port().sent("GET", "/v1/trades/").is_empty());
    assert!(d.port().reallot_calls.is_empty());

    let c = clock();
    let n = 3;
    let core = FakeCore::ok(c.clone()).with_create(Box::new(|i| {
        if i == 1 {
            Vec::new()
        } else {
            vec![ok_row(1_000 + i)]
        }
    }));
    let mut d = driver(core, c, n);
    let run = d.run().unwrap();
    let r = run.reallot.as_ref().unwrap();
    assert_eq!((r.attempts, r.samples.len()), (n, 2));
    assert_eq!(r.incomplete.len(), 1);
    assert_eq!(r.incomplete[0].seq, 1);
    assert_eq!(
        r.incomplete[0].reason,
        format!("create: no metric_latency reallot row within {REALLOT_TIMEOUT:?}")
    );
    // Re-allot trade seq 1 is 1001 + n + 1.
    let id = 1_002 + n as i64;
    assert_eq!(patches_to(d.port(), id), 0);
    assert!(d.port().sent("GET", &format!("/v1/trades/{id}")).is_empty());
    assert_eq!(d.port().reallot_calls, vec![0, 2]);
}

/// (CR-186 d) Two create rows, or a create row with outcome `error`, is an
/// incomplete attempt naming the count or the outcome; no PATCH is sent.
#[test]
fn real_clock_reallot_bad_create_rows_are_incomplete_without_patch() {
    let c = clock();
    let n = 4;
    let core = FakeCore::ok(c.clone()).with_create(Box::new(|i| match i {
        1 => vec![ok_row(2_001), ok_row(2_002)],
        2 => {
            let mut r = ok_row(2_003);
            r.outcome = "error".into();
            vec![r]
        }
        _ => vec![ok_row(1_000 + i)],
    }));
    let mut d = driver(core, c, n);
    let run = d.run().unwrap();
    let r = run.reallot.as_ref().unwrap();
    assert_eq!(r.attempts, n);
    assert_eq!(r.samples.len(), 2);
    let reasons: Vec<(usize, &str)> = r
        .incomplete
        .iter()
        .map(|x| (x.seq, x.reason.as_str()))
        .collect();
    assert_eq!(
        reasons,
        [
            (1, "create: 2 new reallot rows (want 1)"),
            (2, "create: reallot row outcome error (want ok)"),
        ]
    );
    for seq in [1, 2] {
        assert_eq!(patches_to(d.port(), 1_001 + (n + seq) as i64), 0);
    }
    assert_eq!(keyed(d.port(), "PATCH", "-reallot-save-").len(), 2);
    assert_eq!(d.port().reallot_calls, vec![0, 3]);
}

/// (CR-186 e) A GET with `reallot_state` `PENDING`, or a non-200 GET, is an
/// incomplete attempt and no PATCH is sent.
#[test]
fn real_clock_reallot_pending_or_failed_get_is_incomplete_without_patch() {
    let c = clock();
    let n = 3;
    // Re-allot trades are 1004, 1005, 1006.
    let core = FakeCore::ok(c.clone()).with_trade(Box::new(|id| match id {
        1_005 => trade_reply(id, 2, "PENDING"),
        1_006 => reply(404, r#"{"code":1004,"trace_id":"00ab"}"#),
        _ => trade_reply(id, 2, "DONE"),
    }));
    let mut d = driver(core, c, n);
    let run = d.run().unwrap();
    let r = run.reallot.as_ref().unwrap();
    assert_eq!(r.samples.len(), 1);
    let reasons: Vec<(usize, &str)> = r
        .incomplete
        .iter()
        .map(|x| (x.seq, x.reason.as_str()))
        .collect();
    assert_eq!(
        reasons,
        [
            (
                1,
                r#"GET /v1/trades/{id}: reallot_state "PENDING" (want DONE)"#
            ),
            (2, r#"GET /v1/trades/{id}: status 404: {"code":1004}"#),
        ]
    );
    assert_eq!(patches_to(d.port(), 1_004), 1);
    assert_eq!(patches_to(d.port(), 1_005), 0);
    assert_eq!(patches_to(d.port(), 1_006), 0);
    assert_eq!(d.port().reallot_calls, vec![0]);
}

/// (CR-186 f) The create-step rule over plain rows: exactly one new `ok`
/// row passes; no row is Unsupported at seq 0 and failed after; two rows
/// or a non-ok outcome fail; old rows do not count (multiset).
#[test]
fn real_clock_create_rows_rule() {
    let old = vec![ok_row(1), ok_row(1)];
    let mut after = old.clone();
    after.push(ok_row(1));
    assert_eq!(create_from_rows(&old, &after, 0), Ok(()));
    assert_eq!(create_from_rows(&[], &[ok_row(5)], 3), Ok(()));

    let Err(ReallotError::Unsupported(u)) = create_from_rows(&old, &old, 0) else {
        panic!("expected Unsupported");
    };
    assert_eq!(u.flow, Flow::Reallot);
    assert!(
        u.why.contains(
            "no metric_latency reallot row after the trade create's own reallot outbox row"
        ),
        "{}",
        u.why
    );
    assert!(u.to_string().contains(real_clock::DEFECTS));
    assert_eq!(
        create_from_rows(&old, &old, 1),
        Err(ReallotError::Failed(format!(
            "create: no metric_latency reallot row within {REALLOT_TIMEOUT:?}"
        )))
    );
    assert_eq!(
        create_from_rows(&[], &[ok_row(1), ok_row(2)], 1),
        Err(ReallotError::Failed(
            "create: 2 new reallot rows (want 1)".into()
        ))
    );
    for outcome in ["error", "noop"] {
        let mut r = ok_row(1);
        r.outcome = outcome.into();
        assert_eq!(
            create_from_rows(&[], &[r], 1),
            Err(ReallotError::Failed(format!(
                "create: reallot row outcome {outcome} (want ok)"
            )))
        );
    }
}

/// A failed re-allot PATCH is an incomplete `setup:` sample, the attempt
/// still counts and the port is not asked for its points.
#[test]
fn real_clock_reallot_failed_patch_is_incomplete_and_not_measured() {
    let c = clock();
    let n = 3;
    let script: Script = Box::new(move |req, i| match (req.method, i) {
        // PATCH index n + 1 is re-allot sample 1's save.
        ("PATCH", i) if i == n + 1 => (900, reply(409, r#"{"code":2001}"#)),
        _ => ok_script()(req, i),
    });
    let core = FakeCore::new(c.clone(), script, Box::new(|seq| Ok(points(seq))));
    let mut d = driver(core, c, n);
    let run = d.run().unwrap();
    assert_eq!(run.save.samples.len(), n);
    let r = run.reallot.as_ref().unwrap();
    assert_eq!(r.attempts, n);
    assert_eq!(r.samples.len() + r.incomplete.len(), n);
    assert_eq!(r.incomplete.len(), 1);
    assert_eq!(r.incomplete[0].seq, 1);
    assert!(
        r.incomplete[0]
            .reason
            .starts_with("setup: PATCH /v1/trades/{id}: status 409"),
        "{:?}",
        r.incomplete
    );
    assert_eq!(d.port().reallot_calls, vec![0, 2]);
}

/// n attempts in, n attempts out: every attempt is a sample or an
/// incomplete, with no top-up, across a mix of outcomes.
#[test]
fn real_clock_reallot_attempts_equal_samples_plus_incomplete() {
    let c = clock();
    let n = 9;
    let core = FakeCore::new(
        c.clone(),
        ok_script(),
        Box::new(|seq| match seq % 3 {
            0 => Ok(points(seq)),
            1 => Err(ReallotError::Failed(
                "no metric_latency reallot row within 10s".into(),
            )),
            _ => Err(ReallotError::Failed(
                "reallot row outcome noop (want ok)".into(),
            )),
        }),
    );
    let mut d = driver(core, c, n);
    let run = d.run().unwrap();
    let r = run.reallot.as_ref().unwrap();
    assert_eq!(r.attempts, n);
    assert_eq!(r.samples.len(), 3);
    assert_eq!(r.incomplete.len(), 6);
    assert_eq!(r.samples.len() + r.incomplete.len(), r.attempts);
    assert_eq!(d.port().reallot_calls.len(), n);
}

/// CR-184 (D-664): every re-allot throwaway trade is exactly one silver
/// peti, `qty` `"300000"` kg at 1e-4 kg (`contracts/openapi/core-v1.yaml`
/// `Qty.value`; silver `package_qty` 300000 in
/// `contracts/sql/0001_unit_commodity.sql`), and the save flow's trades
/// carry the same qty. The literal is written here, not taken from
/// `real_clock::SILVER_PETI_QTY_E4`, so a change to the constant fails it.
#[test]
fn real_clock_reallot_trade_is_one_silver_peti() {
    let c = clock();
    let n = 3;
    let mut d = driver(FakeCore::ok(c.clone()), c, n);
    d.run().unwrap();
    let core = d.port();
    let trades = core.sent("POST", "/v1/trades");
    let reallot: Vec<&Request> = trades
        .iter()
        .copied()
        .filter(|r| {
            r.header("Idempotency-Key")
                .is_some_and(|k| k.contains("-reallot-trade-"))
        })
        .collect();
    let save: Vec<&Request> = trades
        .iter()
        .copied()
        .filter(|r| {
            r.header("Idempotency-Key")
                .is_some_and(|k| k.contains("-trade-") && !k.contains("-reallot-"))
        })
        .collect();
    assert_eq!(reallot.len(), n, "one re-allot trade per attempt");
    assert_eq!(save.len(), n, "one save trade per attempt");
    for (what, reqs) in [("reallot-trade", &reallot), ("trade", &save)] {
        for r in reqs.iter() {
            let body: serde_json::Value =
                serde_json::from_str(r.body.as_deref().unwrap()).unwrap();
            assert_eq!(body["commodity_id"], 1, "{what}: {body}");
            assert_eq!(body["qty"]["unit_code"], "kg", "{what}: {body}");
            assert_eq!(body["qty"]["value"], "300000", "{what}: {body}");
        }
    }
}

/// A `metric_latency` re-allot row from points (µs) and an outcome.
fn row(p: [Option<i64>; 6], outcome: &str) -> ReallotRow {
    ReallotRow {
        t_commit: p[0],
        t_pickup: p[1],
        t_solve0: p[2],
        t_solve1: p[3],
        t_alloc_commit: p[4],
        t_visible: p[5],
        outcome: outcome.into(),
    }
}

/// The row of [`points`] for sample `seq`, outcome `ok`.
fn ok_row(seq: usize) -> ReallotRow {
    let p = points(seq);
    let v = |x: u64| Some(x as i64);
    row(
        [
            v(p.t_commit_us),
            v(p.t_pickup_us),
            v(p.t_solve0_us),
            v(p.t_solve1_us),
            v(p.t_alloc_commit_us),
            v(p.t_visible_us),
        ],
        "ok",
    )
}

fn failed(r: Result<ReallotPoints, ReallotError>) -> String {
    match r {
        Err(ReallotError::Failed(why)) => why,
        other => panic!("expected Failed, got {other:?}"),
    }
}

fn unsupported(r: Result<ReallotPoints, ReallotError>) -> Unsupported {
    match r {
        Err(ReallotError::Unsupported(u)) => u,
        other => panic!("expected Unsupported, got {other:?}"),
    }
}

/// One new good row gives its six points unchanged.
#[test]
fn real_clock_rows_one_good_row_gives_points_unchanged() {
    let before = vec![ok_row(1)];
    let after = vec![ok_row(1), ok_row(2)];
    assert_eq!(
        sample_from_rows(&before, &after, Some(1_000_000), 2),
        Ok(points(2))
    );
    let raw = row(
        [Some(7), Some(11), Some(13), Some(17), Some(19), Some(23)],
        "ok",
    );
    let got = sample_from_rows(&[], &[raw], None, 0).unwrap();
    assert_eq!(
        [
            got.t_commit_us,
            got.t_pickup_us,
            got.t_solve0_us,
            got.t_solve1_us,
            got.t_alloc_commit_us,
            got.t_visible_us
        ],
        [7, 11, 13, 17, 19, 23]
    );
}

/// A null point fails the sample naming the column; a null t_commit
/// also names core's STAMPS book.
#[test]
fn real_clock_rows_null_point_is_failed_with_reason() {
    let mut r = ok_row(1);
    r.t_solve1 = None;
    let why = failed(sample_from_rows(&[], &[r], None, 1));
    assert!(why.contains("null t_solve1"), "{why}");
    let mut r = ok_row(1);
    r.t_commit = None;
    let why = failed(sample_from_rows(&[], &[r], None, 1));
    assert!(why.contains("t_commit") && why.contains("STAMPS"), "{why}");
}

/// `noop` and `error` rows fail the sample naming the outcome.
#[test]
fn real_clock_rows_noop_and_error_are_failed_with_reason() {
    for outcome in ["noop", "error"] {
        let mut r = ok_row(1);
        r.outcome = outcome.into();
        let why = failed(sample_from_rows(&[], &[r], None, 1));
        assert!(why.contains(&format!("outcome {outcome}")), "{why}");
    }
}

/// A negative point fails the sample naming the column and value.
#[test]
fn real_clock_rows_negative_point_is_failed_with_reason() {
    let mut r = ok_row(1);
    r.t_pickup = Some(-5);
    let why = failed(sample_from_rows(&[], &[r], None, 1));
    assert!(why.contains("negative t_pickup -5"), "{why}");
}

/// No new row after the first sample is a failed sample naming the wait.
#[test]
fn real_clock_rows_no_new_row_after_first_is_failed() {
    let rows = vec![ok_row(1)];
    let why = failed(sample_from_rows(&rows, &rows, Some(1_000_000), 3));
    assert_eq!(
        why,
        format!("no metric_latency reallot row within {REALLOT_TIMEOUT:?}")
    );
}

/// No new row for the first sample stops the run: the stack picked up no
/// product-triggered re-allot (FakeClock).
#[test]
fn real_clock_rows_no_new_row_at_first_sample_is_unsupported() {
    let rows = vec![ok_row(1)];
    let u = unsupported(sample_from_rows(&rows, &rows, None, 0));
    assert_eq!(u.flow, Flow::Reallot);
    assert!(
        u.why.contains("picked up no product-triggered re-allot"),
        "{}",
        u.why
    );
    assert!(u.why.contains("FakeClock"), "{}", u.why);
    assert!(u.to_string().contains(real_clock::DEFECTS));
}

/// Two new rows cannot be told apart: failed sample.
#[test]
fn real_clock_rows_two_new_rows_are_failed() {
    let why = failed(sample_from_rows(&[], &[ok_row(1), ok_row(2)], None, 1));
    assert_eq!(
        why,
        "2 new reallot rows; cannot tell which is this sample's"
    );
}

/// A t_commit not after the previous valid sample's stops the run: core's
/// clock does not move with real time.
#[test]
fn real_clock_rows_unchanged_t_commit_is_unsupported() {
    let prev = points(2).t_commit_us;
    let u = unsupported(sample_from_rows(&[], &[ok_row(2)], Some(prev), 3));
    assert!(u.why.contains("does not move with real time"), "{}", u.why);
    let u = unsupported(sample_from_rows(&[], &[ok_row(1)], Some(prev), 3));
    assert_eq!(u.flow, Flow::Reallot);
}

/// Matching is a multiset difference: a new row equal to an old one is
/// new only when it appears more often than before.
#[test]
fn real_clock_rows_equal_row_counts_as_multiset() {
    let before = vec![ok_row(4), ok_row(4)];
    let same = vec![ok_row(4), ok_row(4)];
    let why = failed(sample_from_rows(&before, &same, Some(1), 5));
    assert!(why.starts_with("no metric_latency reallot row"), "{why}");
    let more = vec![ok_row(4), ok_row(4), ok_row(4)];
    assert_eq!(sample_from_rows(&before, &more, Some(1), 5), Ok(points(4)));
    assert_eq!(real_clock::new_rows(&before, &more), vec![&ok_row(4)]);
}

/// Points that go backwards are passed through unchanged; `evaluate`
/// fails the sample as NonMonotonic with its hop and index.
#[test]
fn real_clock_rows_backwards_points_pass_through_to_evaluate() {
    let mut r = ok_row(1);
    r.t_alloc_commit = Some(r.t_solve1.unwrap() - 1);
    let got = sample_from_rows(&[], &[r.clone()], None, 0).unwrap();
    assert_eq!(got.t_alloc_commit_us as i64, r.t_alloc_commit.unwrap());
    let report = evaluate(&run_input_with(vec![points(0), got]));
    assert!(
        report
            .reasons
            .contains(&Reason::InvalidSample(SampleError::NonMonotonic {
                index: 1,
                hop: Hop::AllocTxn,
            }))
    );
}

fn run_input_with(reallot: Vec<ReallotPoints>) -> super::RunInput {
    super::RunInput {
        commit: COMMIT.into(),
        image_digests: vec![DIGEST.into()],
        save_us: Vec::new(),
        reallot,
        dashboard_us: Vec::new(),
    }
}

/// A counterparty that cannot be created stops the run before any flow.
#[test]
fn real_clock_setup_failure_stops_before_any_flow() {
    struct NoParty(Vec<Request>);
    impl CorePort for NoParty {
        fn send(&mut self, req: &Request) -> Result<Response, HttpError> {
            self.0.push(req.clone());
            Err(HttpError::Connect(std::io::ErrorKind::ConnectionRefused))
        }
        fn reallot_rows(&mut self) -> Result<Vec<ReallotRow>, ReallotError> {
            panic!("re-allot driven after a setup failure");
        }
        fn reallot_wait(&mut self, _: &[ReallotRow]) -> Result<Vec<ReallotRow>, ReallotError> {
            panic!("re-allot driven after a setup failure");
        }
        fn reallot_points(
            &mut self,
            _: usize,
            _: &[ReallotRow],
        ) -> Result<ReallotPoints, ReallotError> {
            panic!("re-allot driven after a setup failure");
        }
    }
    let c = clock();
    let mut d = RealClockDriver::new(
        NoParty(Vec::new()),
        FakeTimer(c),
        Config {
            n: 3,
            legal_entity_id: LEGAL_ENTITY_ID,
        },
    );
    let err = d.run().unwrap_err();
    assert!(err.to_string().contains("POST /v1/parties"), "{err}");
    assert_eq!(d.port().0.len(), 1);
}
