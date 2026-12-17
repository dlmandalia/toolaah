//! Self-tests for the real-clock driver (CR-173). No stack: every test
//! drives [`RealClockDriver`] against [`FakeCore`], an in-memory core that
//! logs each request and answers from a script, and [`FakeTimer`], which
//! only moves when the fake core says a request took time.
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
use std::rc::Rc;
use std::time::Duration;

use super::real_clock::{
    self, Config, CorePort, DASHBOARD_TIMEOUT, HttpCore, RealClockDriver, ReallotError, Request,
    SAMPLE_N, SAVE_TIMEOUT, Timer, Unsupported,
};
use super::{
    DASHBOARD_HARD_US, Flow, Hop, MIN_SAMPLES, ReallotPoints, Reason, SAVE_HARD_US, SampleError,
    evaluate,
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

struct FakeCore {
    clock: Clock,
    requests: Vec<Request>,
    reallot_calls: usize,
    next_trade: i64,
    patches: usize,
    dashboards: usize,
    script: Script,
    reallot: ReallotScript,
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

impl FakeCore {
    fn new(clock: Clock, script: Script, reallot: ReallotScript) -> Self {
        Self {
            clock,
            requests: Vec::new(),
            reallot_calls: 0,
            next_trade: 1_000,
            patches: 0,
            dashboards: 0,
            script,
            reallot,
        }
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
        match (req.method, req.path.as_str()) {
            ("POST", "/v1/parties") => reply(201, &format!(r#"{{"id":{PARTY_ID},"version":1}}"#)),
            ("POST", "/v1/trades") => {
                self.next_trade += 1;
                reply(
                    201,
                    &format!(r#"{{"id":{},"version":1,"ref":"T"}}"#, self.next_trade),
                )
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

    fn reallot_points(&mut self, seq: usize) -> Result<ReallotPoints, ReallotError> {
        self.reallot_calls += 1;
        (self.reallot)(seq)
    }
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
    // Flow order: every save request before the first dashboard request.
    let core = d.port();
    let last_patch = core
        .requests
        .iter()
        .rposition(|r| r.method == "PATCH")
        .unwrap();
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
    assert_eq!(d.port().sent("PATCH", "/v1/trades/").len(), 6);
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
        fn reallot_points(&mut self, seq: usize) -> Result<ReallotPoints, ReallotError> {
            self.0.reallot_points(seq)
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
        Box::new(|_| Err(ReallotError::Unsupported(Unsupported::reallot()))),
    );
    let mut d = driver(core, c, 4);
    let run = d.run().unwrap();
    let u = run.reallot.as_ref().unwrap_err();
    assert_eq!(u.flow, Flow::Reallot);
    assert!(u.to_string().contains(real_clock::DEFECTS));
    assert_eq!(d.port().reallot_calls, 1);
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
    assert_eq!(patches.len(), n);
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

/// The real port reports re-allot as unsupported, naming the defect file,
/// without touching the network.
#[test]
fn real_clock_http_core_reallot_is_unsupported() {
    let mut core = HttpCore {
        addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 9)),
    };
    let err = core.reallot_points(0).unwrap_err();
    let ReallotError::Unsupported(u) = err else {
        panic!("expected Unsupported, got {err:?}");
    };
    assert_eq!(u.flow, Flow::Reallot);
    let msg = u.to_string();
    for p in [
        "t_commit",
        "t_pickup",
        "t_solve0",
        "t_solve1",
        "t_alloc_commit",
        "t_visible",
    ] {
        assert!(msg.contains(p), "{msg}");
    }
    assert!(msg.contains("evidence/CR-173/defects.md"));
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
        fn reallot_points(&mut self, _: usize) -> Result<ReallotPoints, ReallotError> {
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
