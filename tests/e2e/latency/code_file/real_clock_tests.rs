//! Self-tests for the real-clock driver (CR-172, file path CR-180). No stack: every test
//! drives [`RealClockDriver`] against [`FakeStub`], an in-memory stub that
//! logs each call and answers from a script.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]

use std::collections::BTreeSet;
use std::time::Duration;

use serde_json::{Value, json};

use super::super::lib::{GateFailure, LatencyPath};
use super::driver::{DriveError, PathDriver};
use super::real_clock::{
    self, Config, DEFAULT_WAIT, EYES, FILE_FIXTURE_PATH, LKS_GROUP, RealClockDriver, SENDER,
    StubPort, file_message, is_reply_to,
};
use super::sample_timings::SAMPLE_N;
use super::suite::{run_code_file, run_path};
use crate::replay::stub::{SendRecord, StubError, WebhookReply, parse_record};
use crate::replay::timing::parse_iso_utc_micros;

const T0_ISO: &str = "2026-12-17T08:15:00.123456Z";
const T7_ISO: &str = "2026-12-17T08:15:01.987654Z";

/// One logged call on the fake stub.
#[derive(Debug, Clone, PartialEq)]
enum Call {
    Webhook(Value),
    SendsAfter(u64),
}

/// What the fake adds to its send log on poll `poll` (0-based, counted
/// per message) for message `id`.
type Script = Box<dyn FnMut(&str, usize) -> Vec<Value>>;

struct FakeStub {
    calls: Vec<Call>,
    log: Vec<Value>,
    next_seq: u64,
    bridge_status: u16,
    t0: String,
    current: Option<String>,
    poll: usize,
    script: Script,
}

impl FakeStub {
    fn new(script: Script) -> Self {
        Self {
            calls: Vec::new(),
            log: Vec::new(),
            next_seq: 1,
            bridge_status: 200,
            t0: T0_ISO.into(),
            current: None,
            poll: 0,
            script,
        }
    }

    /// Never answers.
    fn silent() -> Self {
        Self::new(Box::new(|_, _| Vec::new()))
    }

    /// Answers each message with a 👀 then a text reply to it at T7.
    fn replying() -> Self {
        Self::new(Box::new(|id, poll| match poll {
            0 => vec![reaction(id, EYES, T0_ISO)],
            1 => vec![text_reply(Some(id), T7_ISO)],
            _ => Vec::new(),
        }))
    }

    fn push(&mut self, mut rec: Value) {
        rec["seq"] = json!(self.next_seq);
        self.next_seq += 1;
        self.log.push(rec);
    }

    fn posted_ids(&self) -> Vec<String> {
        self.calls
            .iter()
            .filter_map(|c| match c {
                Call::Webhook(v) => v["payload"]["id"].as_str().map(str::to_string),
                Call::SendsAfter(_) => None,
            })
            .collect()
    }

    fn posted(&self) -> Vec<Value> {
        self.calls
            .iter()
            .filter_map(|c| match c {
                Call::Webhook(v) => Some(v.clone()),
                Call::SendsAfter(_) => None,
            })
            .collect()
    }
}

impl StubPort for FakeStub {
    fn webhook(&mut self, payload: &Value) -> Result<WebhookReply, StubError> {
        self.calls.push(Call::Webhook(payload.clone()));
        self.current = payload["payload"]["id"].as_str().map(str::to_string);
        self.poll = 0;
        Ok(WebhookReply {
            bridge_status: self.bridge_status,
            t0_micros: parse_iso_utc_micros(&self.t0).unwrap(),
        })
    }

    fn sends_after(&mut self, after: u64) -> Result<Vec<SendRecord>, StubError> {
        self.calls.push(Call::SendsAfter(after));
        if let Some(id) = self.current.clone() {
            let poll = self.poll;
            self.poll += 1;
            for rec in (self.script)(&id, poll) {
                self.push(rec);
            }
        }
        self.log
            .iter()
            .filter(|r| r["seq"].as_u64().unwrap() > after)
            .map(parse_record)
            .collect()
    }
}

fn reaction(target: &str, emoji: &str, at: &str) -> Value {
    json!({
        "seq": 0,
        "kind": "reaction",
        "path": format!("/message/{target}/reaction"),
        "fields": {"phone": "120363000000000000", "emoji": emoji, "message_id": target},
        "message_id": "3EB0AAAAAAAAAAAAAAAAAAAA",
        "received_at": at,
    })
}

fn text_reply(target: Option<&str>, at: &str) -> Value {
    let mut fields = json!({"phone": "120363000000000000", "message": "reply"});
    if let Some(t) = target {
        fields["reply_message_id"] = json!(t);
    }
    json!({
        "seq": 0,
        "kind": "text",
        "path": "/send/message",
        "fields": fields,
        "message_id": "3EB0BBBBBBBBBBBBBBBBBBBB",
        "received_at": at,
    })
}

/// A window short enough for tests that wait for nothing.
fn quick() -> Config {
    Config {
        wait: Duration::from_millis(60),
        poll_pause: Duration::from_millis(2),
    }
}

fn record(v: &Value) -> SendRecord {
    let mut v = v.clone();
    v["seq"] = json!(1);
    parse_record(&v).unwrap()
}

// (a) timeout counted as incomplete

#[test]
fn no_reply_is_a_timeout_naming_the_message() {
    let mut d = RealClockDriver::new(FakeStub::silent(), quick());
    let err = d.drive(LatencyPath::Code, 0).unwrap_err();
    let ids = d.stub().posted_ids();
    assert_eq!(ids.len(), 1, "one webhook per sample");
    assert_eq!(err, DriveError::Timeout { msg_id: ids[0].clone() });
}

#[test]
fn run_path_counts_each_timeout_as_incomplete_and_fails_the_gate() {
    let mut d = RealClockDriver::new(FakeStub::silent(), quick());
    let run = run_path(&mut d, LatencyPath::Code, 3).unwrap();
    assert_eq!((run.report.n, run.report.incomplete), (0, 3));
    assert!(!run.report.pass());
    assert!(run.report.failures.contains(&GateFailure::Incomplete { count: 3 }));
    assert_eq!(d.stub().posted_ids().len(), 3, "every sample was posted");
}

#[test]
fn bridge_status_not_2xx_is_a_timeout() {
    for status in [199u16, 300, 404, 500, 503] {
        let mut fake = FakeStub::replying();
        fake.bridge_status = status;
        let mut d = RealClockDriver::new(fake, quick());
        let r = d.drive(LatencyPath::Code, 0);
        assert!(
            matches!(r, Err(DriveError::Timeout { .. })),
            "bridge {status}: {r:?}"
        );
    }
}

#[test]
fn default_window_is_at_least_the_nfr_1_maximum() {
    assert!(DEFAULT_WAIT >= Duration::from_secs(60));
    assert_eq!(Config::default().wait, DEFAULT_WAIT);
    assert!(Config::default().poll_pause > Duration::ZERO);
    assert!(Config::default().poll_pause < Duration::from_secs(1));
}

// (b) paths other than code and file stop

#[test]
fn every_path_other_than_code_and_file_is_unsupported() {
    for path in LatencyPath::ALL {
        if matches!(path, LatencyPath::Code | LatencyPath::File) {
            continue;
        }
        let mut d = RealClockDriver::new(FakeStub::replying(), quick());
        assert_eq!(d.drive(path, 0), Err(DriveError::Unsupported(path)));
        assert_eq!(
            run_path(&mut d, path, SAMPLE_N),
            Err(DriveError::Unsupported(path))
        );
        assert!(d.stub().calls.is_empty(), "{path:?} posted");
    }
}

// (c) fresh ids

#[test]
fn message_ids_are_unique_across_samples_and_drivers() {
    let mut a = RealClockDriver::new(FakeStub::replying(), quick());
    let mut b = RealClockDriver::new(FakeStub::replying(), quick());
    let n = SAMPLE_N + 10;
    let mut ids = BTreeSet::new();
    for seq in 0..n {
        let sa = a.drive(LatencyPath::Code, seq).unwrap();
        let sb = b.drive(LatencyPath::Code, seq).unwrap();
        assert!(ids.insert(sa.msg_id.clone()), "dup {}", sa.msg_id);
        assert!(ids.insert(sb.msg_id.clone()), "dup {}", sb.msg_id);
    }
    // The same seq twice on one driver still gets a new id.
    let again = a.drive(LatencyPath::Code, 0).unwrap();
    assert!(ids.insert(again.msg_id.clone()), "dup {}", again.msg_id);
    assert_eq!(ids.len(), 2 * n + 1);
    for id in &ids {
        assert!(!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric()), "{id}");
    }
    let posted: BTreeSet<String> = a
        .stub()
        .posted_ids()
        .into_iter()
        .chain(b.stub().posted_ids())
        .collect();
    assert_eq!(posted, ids, "the sample id is the posted message id");
}

#[test]
fn each_sample_posts_one_distinct_code_message_to_the_lks_group() {
    let mut d = RealClockDriver::new(FakeStub::replying(), quick());
    for seq in 0..SAMPLE_N {
        d.drive(LatencyPath::Code, seq).unwrap();
    }
    let posted = d.stub().posted();
    assert_eq!(posted.len(), SAMPLE_N);
    let mut bodies = BTreeSet::new();
    for p in &posted {
        assert_eq!(p["event"], json!("message"), "{p}");
        let m = &p["payload"];
        assert_eq!(m["chat_id"], json!(LKS_GROUP), "{p}");
        assert_eq!(m["is_from_me"], json!(false), "{p}");
        assert!(m["from"].as_str().is_some_and(|f| f.ends_with("@s.whatsapp.net")), "{p}");
        let body = m["body"].as_str().unwrap();
        assert!(!body.trim().is_empty());
        bodies.insert(body.to_string());
        assert!(
            m["timestamp"].as_str().and_then(parse_iso_utc_micros).is_some(),
            "{p}"
        );
    }
    assert_eq!(bodies.len(), SAMPLE_N, "bodies differ per sample (NFR-25)");
    assert_eq!(LKS_GROUP, "120363000000000101@g.us", "fr60_bullion_jid, allowlisted");
    let seed = include_str!("../../../site/seed.sql");
    assert!(seed.contains("'fr60_bullion_jid', 1, '\"120363000000000101@g.us\"'"));
    assert!(seed.contains("'lks_jid_allowlist', 2, '[\"120363000000000101@g.us\""));
}

// (d) t0 and t7 from the stub's ISO strings, in µs

#[test]
fn t0_and_t7_come_from_the_stub_in_micros_and_nothing_else_is_set() {
    let mut d = RealClockDriver::new(FakeStub::replying(), quick());
    let s = d.drive(LatencyPath::Code, 7).unwrap();
    assert_eq!(s.path, LatencyPath::Code);
    assert_eq!(s.outcome, "ok");
    assert_eq!(s.t[0], Some(1_797_495_300_123_456));
    assert_eq!(s.t[7], Some(1_797_495_301_987_654));
    assert_eq!(s.t[0], parse_iso_utc_micros(T0_ISO));
    assert_eq!(s.t[7], parse_iso_utc_micros(T7_ISO));
    assert_eq!(s.e2e_us(), Ok(1_864_198));
    for (p, t) in s.t.iter().enumerate().take(7).skip(1) {
        assert_eq!(*t, None, "t{p} is never filled in");
    }
    assert_eq!(d.stub().posted_ids(), vec![s.msg_id.clone()]);
}

#[test]
fn baseline_seq_is_taken_before_the_post_and_older_sends_are_not_read() {
    // A reply to an earlier message is already in the log.
    let mut fake = FakeStub::replying();
    fake.push(text_reply(Some("OLD1"), T0_ISO));
    fake.push(text_reply(Some("OLD2"), T0_ISO));
    let mut d = RealClockDriver::new(fake, quick());
    d.drive(LatencyPath::Code, 0).unwrap();
    let calls = &d.stub().calls;
    let hook = calls
        .iter()
        .position(|c| matches!(c, Call::Webhook(_)))
        .unwrap();
    assert!(hook > 0, "a baseline read comes before the post: {calls:?}");
    for c in &calls[hook + 1..] {
        assert_eq!(c, &Call::SendsAfter(2), "polls read only after the baseline");
    }
}

// (e) reply matching

#[test]
fn a_reply_for_another_message_and_eyes_for_this_one_are_never_taken() {
    let late = "2026-12-17T08:15:09.000001Z";
    let fake = FakeStub::new(Box::new(move |id, poll| match poll {
        0 => vec![
            reaction(id, EYES, T7_ISO),
            text_reply(Some("SOMEONE-ELSE"), T7_ISO),
            reaction("SOMEONE-ELSE", "\u{1F44D}", T7_ISO),
            text_reply(None, T7_ISO),
        ],
        1 => vec![text_reply(Some(id), late)],
        _ => Vec::new(),
    }));
    let mut d = RealClockDriver::new(fake, quick());
    let s = d.drive(LatencyPath::Code, 0).unwrap();
    assert_eq!(s.t[7], parse_iso_utc_micros(late));
}

#[test]
fn only_eyes_and_other_replies_is_a_timeout() {
    let fake = FakeStub::new(Box::new(|id, poll| match poll {
        0 => vec![
            reaction(id, EYES, T7_ISO),
            text_reply(Some("SOMEONE-ELSE"), T7_ISO),
        ],
        _ => Vec::new(),
    }));
    let mut d = RealClockDriver::new(fake, quick());
    assert!(matches!(
        d.drive(LatencyPath::Code, 0),
        Err(DriveError::Timeout { .. })
    ));
}

#[test]
fn a_non_eyes_reaction_to_this_message_is_its_reply() {
    let fake = FakeStub::new(Box::new(|id, poll| match poll {
        0 => vec![reaction(id, "\u{1F44D}", T7_ISO)],
        _ => Vec::new(),
    }));
    let mut d = RealClockDriver::new(fake, quick());
    let s = d.drive(LatencyPath::Code, 0).unwrap();
    assert_eq!(s.t[7], parse_iso_utc_micros(T7_ISO));
}

#[test]
fn is_reply_to_matches_the_target_id_exactly_and_skips_eyes() {
    let me = "L1A2B3N1";
    assert!(is_reply_to(&record(&text_reply(Some(me), T7_ISO)), me));
    assert!(is_reply_to(&record(&reaction(me, "\u{1F44D}", T7_ISO)), me));
    assert!(!is_reply_to(&record(&reaction(me, EYES, T7_ISO)), me));
    assert!(!is_reply_to(&record(&text_reply(Some("L1A2B3N10"), T7_ISO)), me));
    assert!(!is_reply_to(&record(&text_reply(Some("L1A2B3N"), T7_ISO)), me));
    assert!(!is_reply_to(&record(&text_reply(None, T7_ISO)), me));
    assert!(!is_reply_to(&record(&reaction("other", "\u{1F44D}", T7_ISO)), me));
    assert_eq!(EYES, "\u{1F440}");
}

// (f) no clock call

#[test]
fn the_driver_only_posts_webhooks_and_reads_sends() {
    let mut d = RealClockDriver::new(FakeStub::replying(), quick());
    for seq in 0..5 {
        d.drive(LatencyPath::Code, seq).unwrap();
        d.drive(LatencyPath::File, seq).unwrap();
    }
    let mut silent = RealClockDriver::new(FakeStub::silent(), quick());
    let _ = silent.drive(LatencyPath::Code, 0);
    let _ = silent.drive(LatencyPath::File, 0);
    assert_eq!(d.stub().posted().len(), 10, "one webhook per sample, both paths");
    assert_eq!(silent.stub().posted().len(), 2);
    for c in d.stub().calls.iter().chain(&silent.stub().calls) {
        match c {
            Call::Webhook(v) => {
                let text = v.to_string();
                assert!(!text.contains("clock"), "{text}");
                assert!(!text.contains("advance"), "{text}");
            }
            Call::SendsAfter(_) => {}
        }
    }
}

#[test]
fn the_driver_source_never_touches_a_clock_runner_or_db() {
    let src = include_str!("real_clock.rs");
    for banned in [
        "test/clock",
        "ClockControl",
        "advance",
        "replay::clock",
        "Runner",
        "replay::db",
        "Db::",
        "55432",
    ] {
        assert!(!src.contains(banned), "real_clock.rs mentions {banned:?}");
    }
    assert!(src.contains("> PathDriver for RealClockDriver<"));
    assert!(src.contains("Stopwatch"), "real time comes from Stopwatch");
}

// Module wiring and the live entry

#[test]
fn mod_rs_declares_the_driver_and_documents_the_live_run() {
    let m = include_str!("mod.rs");
    assert!(m.contains("pub mod real_clock;"));
    assert!(m.contains("mod real_clock_tests;"));
    assert!(m.contains("mod live;"));
    assert!(!m.contains("come with the\n//! real run"), "stale doc");
    assert!(!m.contains("comes with the real run"), "stale doc");
    assert!(m.contains("RealClockDriver"));
    assert!(m.contains("U302A_SUMMARY_OUT"));
    assert!(m.contains("-- --ignored"));
    for lint in ["unwrap_used", "expect_used", "panic", "todo", "unimplemented"] {
        assert!(m.contains(&format!("clippy::{lint}")), "deny set keeps {lint}");
    }
}

#[test]
fn live_test_is_ignored_and_never_writes_into_evidence_u302a() {
    let live = include_str!("live.rs");
    assert!(live.contains("#[ignore = \"needs a running compose.test.yml stack"));
    assert!(live.contains("SAMPLE_N"));
    assert!(live.contains("StackLock"));
    assert!(live.contains("U302A_SUMMARY_OUT"));
    assert!(!live.contains("\"evidence\""), "no default path into evidence/");
    assert!(!live.contains("U3.02a/summary"), "no default path into evidence/");
    let tests = include_str!("tests.rs");
    assert!(
        tests.contains("#[ignore = \"needs U3.02a PC-stack evidence after U2.00\"]"),
        "the evidence test stays ignored"
    );
}

#[test]
fn image_digest_list_parses_from_the_environment_value() {
    assert_eq!(
        real_clock::digest_list(" a@sha256:1 , b@sha256:2,,"),
        vec!["a@sha256:1".to_string(), "b@sha256:2".to_string()]
    );
    assert!(real_clock::digest_list("").is_empty());
    assert!(real_clock::digest_list(" , ").is_empty());
}

#[test]
fn iso_utc_round_trips_through_the_stub_parser_to_the_second() {
    for us in [
        0i64,
        951_782_400_000_000,       // 2000-02-29
        1_797_495_300_123_456,     // 2026-12-17T08:15:00.123456Z
        4_102_444_799_999_999,     // 2099-12-31T23:59:59.999999Z
    ] {
        let s = real_clock::iso_utc(us);
        assert_eq!(parse_iso_utc_micros(&s), Some(us - us.rem_euclid(1_000_000)), "{s}");
    }
    assert_eq!(real_clock::iso_utc(1_797_495_300_123_456), "2026-12-17T08:15:00Z");
}

#[test]
fn code_body_is_the_golden_gc_01d_code_case_with_a_stepped_qty_and_price() {
    let gc = include_str!("../../../golden/booking/gc-01d.json");
    assert!(gc.contains("\"path\": \"code\""));
    assert!(gc.contains("\"body\": \"2 peti with GST price 180300 Parekh brothers Rajkot\""));
    assert_eq!(
        real_clock::code_body(0),
        "3 peti with GST price 180301 Parekh brothers Rajkot"
    );
    assert_eq!(
        real_clock::code_body(199),
        "202 peti with GST price 180500 Parekh brothers Rajkot"
    );
    let all: BTreeSet<String> = (0..1_000).map(real_clock::code_body).collect();
    assert_eq!(all.len(), 1_000);
}

#[test]
fn code_samples_never_share_a_dup_key_qty_or_the_probe_qty() {
    // The NFR-25 duplicate key is party, commodity, qty, premium and trade
    // day; price is not in it. Every code sample of a run must book, so the
    // peti count (the qty) differs per sample and never equals the probe's 2.
    let peti = |seq: usize| -> usize {
        let body = real_clock::code_body(seq);
        let (n, rest) = body.split_once(' ').unwrap();
        assert!(rest.starts_with("peti with GST price "), "{body}");
        assert!(rest.ends_with(" Parekh brothers Rajkot"), "{body}");
        n.parse().unwrap()
    };
    let all: BTreeSet<usize> = (0..SAMPLE_N + 10).map(peti).collect();
    assert_eq!(all.len(), SAMPLE_N + 10, "one qty per sample");
    assert!(!all.contains(&2), "the probe books 2 peti");
    assert!(all.iter().all(|&p| p > 0));
    assert_eq!(real_clock::CODE_FIRST_PETI, 3);
}

// (g) file path (CR-180): one CR-177 PDF document webhook per sample

/// A file-path reply as core sends it: a text quoting the message.
fn file_read_reply(target: &str, at: &str) -> Value {
    let mut v = text_reply(Some(target), at);
    v["fields"]["message"] = json!("File read: packing list, 3 bars. Checks passed.");
    v
}

#[test]
fn file_path_posts_one_packing_list_document_to_the_lks_group() {
    let mut d = RealClockDriver::new(FakeStub::replying(), quick());
    let s = d.drive(LatencyPath::File, 0).unwrap();
    assert_eq!(s.path, LatencyPath::File, "a file sample is labelled file");
    let posted = d.stub().posted();
    assert_eq!(posted.len(), 1, "exactly one webhook per file sample");
    let m = &posted[0]["payload"];
    assert_eq!(m["document"]["path"], json!("statics/media/packing_list.pdf"));
    assert_eq!(m["chat_id"], json!(LKS_GROUP));
    assert_eq!(m["id"], json!(s.msg_id), "the posted id is the sample's id");
    assert_eq!(d.stub().posted_ids(), vec![s.msg_id.clone()]);
}

#[test]
fn file_message_has_the_code_message_envelope_and_the_cr177_document() {
    let ts = "2026-12-17T08:15:00Z";
    let f = file_message("LATxN1S3", 3, ts);
    let c = real_clock::code_message("LATxN1S3", 3, ts);
    assert_eq!(f["event"], json!("message"));
    assert_eq!(f["device_id"], c["device_id"], "same device as the code envelope");
    let m = &f["payload"];
    assert_eq!(m["id"], json!("LATxN1S3"));
    assert_eq!(m["chat_id"], json!(LKS_GROUP));
    assert_eq!(m["from"], json!(SENDER));
    assert_eq!(m["is_from_me"], json!(false));
    assert_eq!(m["timestamp"], json!(ts));
    assert_eq!(m["body"], json!("packing list"));
    assert_eq!(
        m["document"],
        json!({"path": "statics/media/packing_list.pdf", "caption": "packing list"})
    );
    assert_eq!(FILE_FIXTURE_PATH, "statics/media/packing_list.pdf");
    assert_eq!(m["document"]["path"], json!(FILE_FIXTURE_PATH));
    // Only the file shape differs from the code envelope.
    for k in ["id", "chat_id", "from", "is_from_me", "timestamp"] {
        assert_eq!(m[k], c["payload"][k], "{k}");
    }
    assert!(c["payload"].get("document").is_none(), "code messages carry no document");
}

#[test]
fn file_fixture_is_the_one_the_stub_serves_and_its_cr177_shape() {
    // The stub serves `statics/media/<name>` from fixtures/media/ (CR-177).
    let pdf = include_bytes!("../../../../toolaah-gowa-stub/fixtures/media/packing_list.pdf");
    assert!(pdf.starts_with(b"%PDF"), "the served fixture is a PDF");
    let name = FILE_FIXTURE_PATH.strip_prefix("statics/media/").unwrap();
    assert_eq!(name, "packing_list.pdf");
    let shipped: Value = serde_json::from_str(include_str!(
        "../../../../toolaah-gowa-stub/fixtures/inbound_document_pdf.json"
    ))
    .unwrap();
    let ours = file_message("X1", 0, "2026-12-17T08:15:00Z");
    assert_eq!(ours["payload"]["document"], shipped["payload"]["document"]);
    assert_eq!(ours["payload"]["body"], shipped["payload"]["body"]);
    assert_eq!(ours["device_id"], shipped["device_id"]);
    // But to the allowlisted group, not the fixture's unlisted one.
    assert_ne!(ours["payload"]["chat_id"], shipped["payload"]["chat_id"]);
}

#[test]
fn run_code_file_completes_both_paths_when_both_are_answered() {
    let mut d = RealClockDriver::new(FakeStub::replying(), quick());
    let run = run_code_file(&mut d, 4).unwrap();
    for (path, r) in [(LatencyPath::Code, &run.code.report), (LatencyPath::File, &run.file.report)] {
        assert_eq!(r.path, path);
        assert_eq!((r.n, r.incomplete, r.wrong_path), (4, 0, 0), "{path:?}");
    }
    let posted = d.stub().posted();
    assert_eq!(posted.len(), 8, "4 code then 4 file");
    for p in &posted[..4] {
        assert!(p["payload"].get("document").is_none(), "code first: {p}");
    }
    for p in &posted[4..] {
        assert_eq!(p["payload"]["document"]["path"], json!(FILE_FIXTURE_PATH), "{p}");
    }
    // run_path Code then File on a fresh driver gives the same counts.
    let mut e = RealClockDriver::new(FakeStub::replying(), quick());
    let code = run_path(&mut e, LatencyPath::Code, 3).unwrap();
    let file = run_path(&mut e, LatencyPath::File, 3).unwrap();
    assert_eq!((code.report.n, file.report.n), (3, 3));
    assert_eq!((file.report.incomplete, file.report.wrong_path), (0, 0));
}

#[test]
fn file_ids_are_unique_across_samples_paths_and_drivers() {
    let mut a = RealClockDriver::new(FakeStub::replying(), quick());
    let mut b = RealClockDriver::new(FakeStub::replying(), quick());
    let n = SAMPLE_N + 10;
    let mut ids = BTreeSet::new();
    for seq in 0..n {
        for d in [&mut a, &mut b] {
            let f = d.drive(LatencyPath::File, seq).unwrap();
            assert_eq!(f.path, LatencyPath::File);
            assert!(ids.insert(f.msg_id.clone()), "dup file id {}", f.msg_id);
        }
    }
    // Code and file samples of one driver at the same seq never share an id.
    for seq in 0..5 {
        let c = a.drive(LatencyPath::Code, seq).unwrap();
        assert!(ids.insert(c.msg_id.clone()), "code id reused a file id {}", c.msg_id);
    }
    assert_eq!(ids.len(), 2 * n + 5);
    for id in &ids {
        assert!(!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric()), "{id}");
    }
    let posted: BTreeSet<String> = a
        .stub()
        .posted_ids()
        .into_iter()
        .chain(b.stub().posted_ids())
        .collect();
    assert_eq!(posted, ids, "every sample id is its posted message id");
}

#[test]
fn file_sample_with_no_reply_is_a_timeout_and_counted_incomplete() {
    let mut d = RealClockDriver::new(FakeStub::silent(), quick());
    let err = d.drive(LatencyPath::File, 0).unwrap_err();
    let ids = d.stub().posted_ids();
    assert_eq!(ids.len(), 1);
    assert_eq!(err, DriveError::Timeout { msg_id: ids[0].clone() });

    let mut d = RealClockDriver::new(FakeStub::silent(), quick());
    let run = run_path(&mut d, LatencyPath::File, 3).unwrap();
    assert_eq!(run.report.path, LatencyPath::File);
    assert_eq!((run.report.n, run.report.incomplete), (0, 3));
    assert!(!run.report.pass());
    assert!(run.report.failures.contains(&GateFailure::Incomplete { count: 3 }));
    assert_eq!(d.stub().posted_ids().len(), 3, "every file sample was posted");
}

#[test]
fn file_bridge_status_not_2xx_is_a_timeout() {
    for status in [199u16, 300, 413, 500, 502] {
        let mut fake = FakeStub::replying();
        fake.bridge_status = status;
        let mut d = RealClockDriver::new(fake, quick());
        let r = d.drive(LatencyPath::File, 0);
        assert!(
            matches!(r, Err(DriveError::Timeout { .. })),
            "bridge {status}: {r:?}"
        );
    }
}

#[test]
fn file_reply_is_matched_by_id_and_only_t0_and_t7_are_set() {
    let late = "2026-12-17T08:15:09.000001Z";
    let fake = FakeStub::new(Box::new(move |id, poll| match poll {
        0 => vec![
            reaction(id, EYES, T0_ISO),
            file_read_reply("SOMEONE-ELSE", T7_ISO),
            text_reply(None, T7_ISO),
        ],
        1 => vec![file_read_reply(id, late)],
        _ => Vec::new(),
    }));
    let mut d = RealClockDriver::new(fake, quick());
    let s = d.drive(LatencyPath::File, 4).unwrap();
    assert_eq!(s.path, LatencyPath::File);
    assert_eq!(s.outcome, "ok");
    assert_eq!(s.t[0], parse_iso_utc_micros(T0_ISO), "t0 is the webhook t0");
    assert_eq!(s.t[0], Some(1_797_495_300_123_456));
    assert_eq!(s.t[7], parse_iso_utc_micros(late), "t7 is its own reply's received_at");
    assert_eq!(s.t[7], Some(1_797_495_309_000_001));
    for (p, t) in s.t.iter().enumerate() {
        if p != 0 && p != 7 {
            assert_eq!(*t, None, "t{p} is never filled in");
        }
    }
}

#[test]
fn file_sample_with_only_eyes_and_other_replies_is_a_timeout() {
    let fake = FakeStub::new(Box::new(|id, poll| match poll {
        0 => vec![reaction(id, EYES, T7_ISO), file_read_reply("SOMEONE-ELSE", T7_ISO)],
        _ => Vec::new(),
    }));
    let mut d = RealClockDriver::new(fake, quick());
    assert!(matches!(
        d.drive(LatencyPath::File, 0),
        Err(DriveError::Timeout { .. })
    ));
}

#[test]
fn file_baseline_is_read_before_the_post_and_older_sends_are_skipped() {
    let mut fake = FakeStub::replying();
    fake.push(file_read_reply("OLD1", T0_ISO));
    fake.push(file_read_reply("OLD2", T0_ISO));
    fake.push(file_read_reply("OLD3", T0_ISO));
    let mut d = RealClockDriver::new(fake, quick());
    d.drive(LatencyPath::File, 0).unwrap();
    let calls = &d.stub().calls;
    let hook = calls
        .iter()
        .position(|c| matches!(c, Call::Webhook(_)))
        .unwrap();
    assert!(hook > 0, "a baseline read comes before the post: {calls:?}");
    for c in &calls[hook + 1..] {
        assert_eq!(c, &Call::SendsAfter(3), "polls read only after the baseline");
    }
}

#[test]
fn file_bodies_are_one_fixture_and_timestamps_parse() {
    let mut d = RealClockDriver::new(FakeStub::replying(), quick());
    for seq in 0..20 {
        d.drive(LatencyPath::File, seq).unwrap();
    }
    for p in d.stub().posted() {
        let m = &p["payload"];
        assert_eq!(m["document"]["path"], json!(FILE_FIXTURE_PATH), "{p}");
        assert!(m.get("image").is_none() && m.get("video").is_none(), "{p}");
        assert!(
            m["timestamp"].as_str().and_then(parse_iso_utc_micros).is_some(),
            "{p}"
        );
    }
}

#[test]
fn drive_routes_file_to_one_shared_wait_loop() {
    let src = include_str!("real_clock.rs");
    let code = src.split("\n#[cfg(test)]").next().unwrap();
    assert!(code.contains("LatencyPath::File => self.drive_file(seq)"), "File is routed");
    assert!(code.contains("LatencyPath::Code => self.drive_code(seq)"));
    assert!(code.contains("pub const FILE_FIXTURE_PATH: &str = \"statics/media/packing_list.pdf\""));
    assert_eq!(code.matches("loop {").count(), 1, "code and file share one wait loop");
    assert_eq!(code.matches(".webhook(").count(), 1, "one post site");
    assert_eq!(code.matches("is_reply_to(r,").count(), 1, "one match site");
}

#[test]
fn docs_no_longer_say_the_file_path_is_unsupported() {
    for (name, src) in [("real_clock.rs", include_str!("real_clock.rs")), ("mod.rs", include_str!("mod.rs"))] {
        assert!(!src.contains("file path returns `Unsupported(File)`"), "{name}: stale doc");
        assert!(!src.contains("file path is `Unsupported(File)`"), "{name}: stale doc");
        assert!(!src.contains("forwards no `media_ref`"), "{name}: stale doc");
        assert!(src.contains("packing_list.pdf"), "{name} describes the file sample");
        assert!(src.contains("evidence/CR-180/run.sh"), "{name} names the run script");
    }
}
