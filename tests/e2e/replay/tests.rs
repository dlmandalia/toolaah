//! U2.22 tests (issue #161): AT-NFR-1-a, AT-NFR-4-a, the smoke test, and
//! edge cases. Corpus tests read `tests/golden/booking` (U2.21) and run in
//! the gate. Stack tests need `docker compose -f compose.test.yml up -d
//! --wait`; `factory/checks.sh` starts no stack, so they carry
//! `#[ignore = "needs compose.test.yml stack (U2.00 PC run)"]` (like
//! `stack::tests::stack_live_health`) and run with `--include-ignored` on
//! the PC. When run, a missing stack or corpus fails with the reason; they
//! never skip. The `harness_*` tests check the harness itself.
//!
//! Failure messages name case ids and counts only; they never print a
//! fixture body.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use super::addrs;
use super::clock;
use super::corpus::{self, CorpusError, GoldenCase, PathClass};
use super::runner::{self, CaseOutcome, Config, EYES, Runner, THUMBS_UP};
use super::stub::Stub;
use super::timing::{self, Stopwatch, TimingRecord};

// ---------- helpers ----------

fn runner() -> Runner {
    match Runner::connect(Config::default()) {
        Ok(r) => r,
        Err(e) => panic!("replay stack unavailable on {}: {e}", std::env::consts::OS),
    }
}

fn corpus_or_fail() -> Vec<GoldenCase> {
    match Runner::load_corpus() {
        Ok(c) => c,
        Err(e) => panic!("golden corpus (U2.21) unavailable: {e}"),
    }
}

/// Replays every case; panics with the case id on a harness error.
fn replay_all(r: &mut Runner, cases: &[GoldenCase]) -> Vec<CaseOutcome> {
    cases
        .iter()
        .map(|c| {
            r.replay_case(c)
                .unwrap_or_else(|e| panic!("replaying {}: {e}", c.id))
        })
        .collect()
}

/// `id: mismatch; mismatch` lines for every failing case.
fn failures(cases: &[GoldenCase], outs: &[CaseOutcome]) -> Vec<String> {
    cases
        .iter()
        .zip(outs)
        .filter_map(|(c, o)| {
            let bad = runner::check(&c.expect, o);
            (!bad.is_empty()).then(|| format!("{}: {}", c.id, bad.join("; ")))
        })
        .collect()
}

fn all_timings(outs: &[CaseOutcome]) -> Vec<&TimingRecord> {
    outs.iter().flat_map(|o| o.timings.iter()).collect()
}

/// Normalised GC token: `GC-01a` / `gc01a` / `01a` -> `01a`.
fn gc_token(id: &str) -> String {
    let l = id.trim().to_ascii_lowercase();
    let l = l.strip_prefix("gc").unwrap_or(&l);
    l.trim_start_matches(['-', '_', ' ']).to_string()
}

fn unbound_addr() -> SocketAddr {
    let l = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)).unwrap();
    let a = l.local_addr().unwrap();
    drop(l);
    a
}

fn tmp_case_dir(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("u222-golden-{tag}-{}", std::process::id()))
}

fn valid_case_json(id: &str) -> Value {
    json!({
        "id": id,
        "chat_line": "line",
        "wa_msg_json": {"event": "message", "payload": {"id": "M1", "chat_id": "919800000001@s.whatsapp.net", "body": "x"}},
        "expect": {"writes": 0, "asks": 0, "reply_re": null, "eyes": false}
    })
}

// ---------- required tests (issue #161) ----------

/// Smoke: the stack is up, the corpus loads, and one booking case
/// (GC-01a when present) replays end to end and matches `expect`.
#[test]
#[ignore = "needs compose.test.yml stack (U2.00 PC run)"]
fn golden_wa_set_wired_replay_harness_p_smoke() {
    let cases = corpus_or_fail();
    let case = cases
        .iter()
        .find(|c| gc_token(&c.id) == "01a")
        .unwrap_or(&cases[0]);
    let mut r = runner();
    let out = r
        .replay_case(case)
        .unwrap_or_else(|e| panic!("replaying {}: {e}", case.id));
    let bad = runner::check(&case.expect, &out);
    assert!(bad.is_empty(), "{}: {}", case.id, bad.join("; "));
    assert_eq!(
        out.timings.len(),
        case.messages.len(),
        "one timing record per message"
    );
    assert!(
        out.timings.iter().all(|t| t.t[0].is_some()),
        "{}: t0 missing",
        case.id
    );
}

/// AT-NFR-1-a (NFR-1): replaying the golden set on the fake clock, the
/// virtual reply latency t0 -> t7 has p95 <= 8 s (cloud), each path class
/// meets its own p95 `reply_deadline`, and no reply takes 60 s or more.
#[test]
#[ignore = "needs compose.test.yml stack (U2.00 PC run)"]
fn at_nfr_1_a() {
    let cases = corpus_or_fail();
    let mut r = runner();
    let outs = replay_all(&mut r, &cases);

    let mut by_path: BTreeMap<PathClass, Vec<u64>> = BTreeMap::new();
    let mut all = Vec::new();
    for (c, o) in cases.iter().zip(&outs) {
        for t in &o.timings {
            assert!(t.t[0].is_some(), "{} {}: t0 not recorded", c.id, t.msg_id);
            if let Some(ms) = t.reply_latency_ms() {
                by_path.entry(c.path).or_default().push(ms);
                all.push(ms);
            }
        }
    }
    assert!(
        !all.is_empty(),
        "no message produced a reply send: nothing to measure for NFR-1"
    );
    let p95 = timing::percentile(&all, 95).unwrap();
    assert!(
        p95 <= timing::DEADLINE_CLOUD_MS,
        "NFR-1 reply p95 {p95} ms > {} ms",
        timing::DEADLINE_CLOUD_MS
    );
    let max = *all.iter().max().unwrap();
    assert!(
        max < timing::MAX_REPLY_MS,
        "NFR-1 max reply {max} ms >= 60 s"
    );
    for (path, v) in &by_path {
        let p = timing::percentile(v, 95).unwrap();
        assert!(
            p <= path.deadline_ms(),
            "NFR-1 {path:?} p95 {p} ms > {} ms",
            path.deadline_ms()
        );
    }
}

/// AT-NFR-4-a (NFR-4): the same golden replay passes unchanged on this OS
/// (CI runs it on Linux and the Windows PC), through loopback TCP only,
/// and the corpus reads the same with a BOM and CRLF line ends.
#[test]
#[ignore = "needs compose.test.yml stack (U2.00 PC run)"]
fn at_nfr_4_a() {
    let os = std::env::consts::OS;
    for svc in crate::stack::SERVICES.iter().filter_map(|s| s.host_addr) {
        assert!(
            svc.ip().is_loopback(),
            "{os}: non-loopback stack address {svc}"
        );
    }
    let cases = corpus_or_fail();
    for c in &cases {
        let text = std::fs::read_to_string(&c.source).unwrap();
        let windows = format!(
            "\u{feff}{}",
            text.replace("\r\n", "\n").replace('\n', "\r\n")
        );
        let a = corpus::parse_cases(&text, &c.source).unwrap();
        let b = corpus::parse_cases(&windows, &c.source)
            .unwrap_or_else(|e| panic!("{os}: {} fails with BOM+CRLF: {e}", c.id));
        assert_eq!(
            a.iter()
                .map(|x| (&x.id, x.expect.writes, x.expect.asks, x.expect.eyes))
                .collect::<Vec<_>>(),
            b.iter()
                .map(|x| (&x.id, x.expect.writes, x.expect.asks, x.expect.eyes))
                .collect::<Vec<_>>(),
            "{os}: {} reads differently with BOM+CRLF",
            c.id
        );
    }
    let mut r = runner();
    let outs = replay_all(&mut r, &cases);
    let bad = failures(&cases, &outs);
    assert!(
        bad.is_empty(),
        "{os}: {} case(s) failed:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

// ---------- edge tests ----------

/// The U2.21 corpus holds every booking case 04-lld/02-w2-ops §6 names.
#[test]
fn golden_corpus_has_every_booking_case() {
    let cases = corpus_or_fail();
    let tokens: Vec<String> = cases.iter().map(|c| gc_token(&c.id)).collect();
    let need = [
        "01a", "01b", "01c", "01d", "01e", "01f", "01g", "01h", "01i", "02", "03a", "03b", "04a",
        "04b",
    ];
    let missing: Vec<&str> = need
        .iter()
        .copied()
        .filter(|n| !tokens.iter().any(|t| t == n || t.starts_with(n)))
        .collect();
    assert!(
        missing.is_empty(),
        "golden booking cases missing: {missing:?}"
    );
}

/// Every case whose `expect.writes` is 0 leaves no ledger object, no trade
/// row and no 👍 (GC-01e/f/g/h, 04b...).
#[test]
#[ignore = "needs compose.test.yml stack (U2.00 PC run)"]
fn replay_zero_write_cases_write_nothing() {
    let cases: Vec<GoldenCase> = corpus_or_fail()
        .into_iter()
        .filter(|c| c.expect.writes == 0)
        .collect();
    assert!(
        !cases.is_empty(),
        "corpus has no zero-write case (GC-01e/f/g/h, 04b expected)"
    );
    let mut r = runner();
    for c in &cases {
        let o = r
            .replay_case(c)
            .unwrap_or_else(|e| panic!("replaying {}: {e}", c.id));
        assert_eq!(o.writes, 0, "{}: ledger objects written", c.id);
        assert_eq!(o.trades, 0, "{}: trade rows written", c.id);
        assert!(
            !o.has_reaction(THUMBS_UP),
            "{}: 👍 sent for a zero-write case",
            c.id
        );
    }
}

/// An AI-routed message with no `tests/ai-fixtures` key gets `invalid`
/// from the mock and fails closed: claim settles, no write, no trade, no 👍
/// (03-hld-test.md §3).
#[test]
#[ignore = "needs compose.test.yml stack (U2.00 PC run)"]
fn replay_missing_ai_fixture_key_fails_closed() {
    let cases = corpus_or_fail();
    let mut r = runner();
    let template = &cases[0];
    let mut p = r.prepare(template).unwrap();
    p.messages.truncate(1);
    p.msg_ids.truncate(1);
    let nonce = r.fresh_id();
    // Free prose, no digits: the code parser cannot read it, so it goes to
    // AI; the unique nonce makes a fixture hit impossible.
    let body = format!("please book two peti for chintamani at minus eleven hundred ref {nonce}");
    p.messages[0]["payload"]["body"] = Value::String(body);
    let o = r.replay_prepared(&p, None).unwrap();
    assert!(
        (200..300).contains(&o.bridge_statuses[0]),
        "bridge rejected the webhook: {}",
        o.bridge_statuses[0]
    );
    assert_eq!(o.writes, 0, "missing AI fixture must not write");
    assert_eq!(o.trades, 0, "missing AI fixture must not create a trade");
    assert!(
        !o.has_reaction(THUMBS_UP),
        "missing AI fixture must not send 👍"
    );
    let states = o
        .claim_states
        .get(&p.msg_ids[0])
        .cloned()
        .unwrap_or_default();
    assert!(!states.is_empty(), "no msg_claim row for the message");
    assert!(
        states.iter().all(|s| s != "IN_PROGRESS"),
        "claim stuck IN_PROGRESS after the fake clock passed the lease: {states:?}"
    );
}

/// `POST /v1/test/clock` takes `advance` and `set` on core and bridge, and
/// rejects a body with both or neither (03-hld-test.md §4).
#[test]
#[ignore = "needs compose.test.yml stack (U2.00 PC run)"]
fn clock_advance_and_set_on_core_and_bridge() {
    let r = runner();
    r.clock.advance_ms(1_000).expect("advance 1 s");
    r.clock.set("2026-11-27T04:30:00Z").expect("set wall clock");
    r.clock.advance_ms(45_000).expect("advance 45 s");
    for (target, addr) in [
        ("toolaah-core", r.clock.core),
        ("toolaah-wa-bridge", r.clock.bridge),
    ] {
        for bad in [
            json!({}),
            json!({"set": "2026-11-27T04:30:00Z", "advance_ms": 5}),
        ] {
            let resp = clock::raw(addr, target, &bad, r.cfg.http_timeout).unwrap();
            assert!(
                (400..500).contains(&resp.status),
                "{target}: clock body {bad} answered {}, want 4xx",
                resp.status
            );
        }
    }
}

/// Every replayed message gets a timing record with t0, ordered points,
/// and t7 when its case expects a reply; M35 adds one `metric_latency` row
/// per replied message, each hop pair ordered on its own host.
#[test]
#[ignore = "needs compose.test.yml stack (U2.00 PC run)"]
fn replay_records_t0_to_t7_per_message() {
    let cases = corpus_or_fail();
    let mut r = runner();
    let rows_before = r.db.latency_rows().unwrap();
    let outs = replay_all(&mut r, &cases);
    let total_msgs: usize = cases.iter().map(|c| c.messages.len()).sum();
    let timings = all_timings(&outs);
    assert_eq!(timings.len(), total_msgs, "one timing record per message");
    for t in &timings {
        assert!(t.t[0].is_some(), "{} {}: no t0", t.case_id, t.msg_id);
        assert!(
            t.is_ordered(),
            "{} {}: points out of order",
            t.case_id,
            t.msg_id
        );
    }
    for (c, o) in cases.iter().zip(&outs) {
        if c.expect.reply_re.is_some() || c.expect.asks > 0 {
            let last = o.timings.last().unwrap();
            assert!(last.t[7].is_some(), "{}: reply expected but no t7", c.id);
        }
    }
    let replied = timings.iter().filter(|t| t.t[7].is_some()).count() as u64;
    let rows_after = r.db.latency_rows().unwrap();
    assert!(
        rows_after.saturating_sub(rows_before) >= replied,
        "metric_latency gained {} row(s) for {replied} replied message(s)",
        rows_after.saturating_sub(rows_before)
    );
    let hops = r.db.latency_hops().unwrap();
    let full: Vec<_> = hops
        .iter()
        .filter(|h| h.iter().all(Option::is_some))
        .collect();
    assert!(
        !full.is_empty() || replied == 0,
        "no metric_latency row has all of t0..t7"
    );
    for h in full {
        let v: Vec<i64> = h.iter().map(|x| x.unwrap()).collect();
        // bridge: t0<=t1, t6<=t7; core: t2<=t3<=t4<=t5 (per-host monotonic).
        assert!(
            v[0] <= v[1] && v[6] <= v[7],
            "bridge hops out of order: {v:?}"
        );
        assert!(
            v[2] <= v[3] && v[3] <= v[4] && v[4] <= v[5],
            "core hops out of order: {v:?}"
        );
    }
}

/// Harness overhead per message (real time outside I/O and pauses) is
/// within the M36 budget p50 5 ms / p99 20 ms / max 50 ms.
#[test]
#[ignore = "needs compose.test.yml stack (U2.00 PC run)"]
fn replay_harness_overhead_within_5_20_50_ms() {
    let cases = corpus_or_fail();
    let mut r = runner();
    let outs = replay_all(&mut r, &cases);
    let o: Vec<Duration> = all_timings(&outs).iter().map(|t| t.overhead).collect();
    assert!(!o.is_empty(), "no message replayed");
    let p50 = timing::percentile(&o, 50).unwrap();
    let p99 = timing::percentile(&o, 99).unwrap();
    let max = *o.iter().max().unwrap();
    assert!(
        p50 <= timing::OVERHEAD_P50,
        "harness overhead p50 {p50:?} > 5 ms"
    );
    assert!(
        p99 <= timing::OVERHEAD_P99,
        "harness overhead p99 {p99:?} > 20 ms"
    );
    assert!(
        max <= timing::OVERHEAD_MAX,
        "harness overhead max {max:?} > 50 ms"
    );
}

/// The full golden set replays within 5 min of real time on the fake clock.
#[test]
#[ignore = "needs compose.test.yml stack (U2.00 PC run)"]
fn full_golden_set_replays_within_5_min_on_fake_clock() {
    let cases = corpus_or_fail();
    let mut r = runner();
    let sw = Stopwatch::new();
    let start = sw.now();
    let outs = replay_all(&mut r, &cases);
    let took = sw.now().saturating_sub(start);
    assert_eq!(outs.len(), cases.len());
    assert!(
        took <= timing::FULL_SET_BUDGET,
        "full golden set took {took:?} > 5 min"
    );
}

/// Re-delivering the same webhook (same message ids) writes nothing new
/// (NFR-25 claim idempotency): ledger objects and trades are unchanged.
#[test]
#[ignore = "needs compose.test.yml stack (U2.00 PC run)"]
fn replay_duplicate_webhook_is_idempotent() {
    let cases = corpus_or_fail();
    let case = cases
        .iter()
        .find(|c| c.expect.writes > 0)
        .expect("corpus has no case with writes > 0");
    let mut r = runner();
    let p = r.prepare(case).unwrap();
    let first = r.replay_prepared(&p, Some(&case.expect)).unwrap();
    assert_eq!(
        first.writes, case.expect.writes,
        "{}: first delivery writes",
        case.id
    );
    let second = r.replay_prepared(&p, None).unwrap();
    assert_eq!(
        second.writes, first.writes,
        "{}: duplicate delivery wrote more ledger objects",
        case.id
    );
    assert_eq!(
        second.trades, first.trades,
        "{}: duplicate delivery added trades",
        case.id
    );
    assert_eq!(
        second.asks, 0,
        "{}: duplicate delivery opened a new ask",
        case.id
    );
}

// ---------- harness self-tests (no stack) ----------

/// Loading fails closed: each missing or mistyped key, a bad regex, a
/// duplicate id and an empty directory are errors, never skipped cases.
#[test]
fn harness_corpus_loader_fails_closed() {
    let f = Path::new("case.json");
    assert!(corpus::parse_case(&valid_case_json("GC-x"), f).is_ok());
    let removals: [(&str, &[&str]); 8] = [
        ("id", &["id"]),
        ("chat_line", &["chat_line"]),
        ("wa_msg_json", &["wa_msg_json"]),
        ("expect", &["expect"]),
        ("expect.writes", &["expect", "writes"]),
        ("expect.asks", &["expect", "asks"]),
        ("expect.reply_re", &["expect", "reply_re"]),
        ("expect.eyes", &["expect", "eyes"]),
    ];
    for (field, path) in removals {
        let mut v = valid_case_json("GC-x");
        match path {
            [k] => {
                v.as_object_mut().unwrap().remove(*k);
            }
            [a, k] => {
                v[*a].as_object_mut().unwrap().remove(*k);
            }
            _ => unreachable!(),
        }
        match corpus::parse_case(&v, f) {
            Err(CorpusError::Field { field: got, .. }) => assert_eq!(got, field),
            other => panic!("missing {field}: want Field error, got {other:?}"),
        }
    }
    let mut v = valid_case_json("GC-x");
    v["expect"]["writes"] = json!(-1);
    assert!(
        corpus::parse_case(&v, f).is_err(),
        "negative writes accepted"
    );
    let mut v = valid_case_json("GC-x");
    v["expect"]["reply_re"] = json!("(unclosed");
    assert!(corpus::parse_case(&v, f).is_err(), "bad regex accepted");
    let mut v = valid_case_json("GC-x");
    v["wa_msg_json"]["payload"]
        .as_object_mut()
        .unwrap()
        .remove("id");
    assert!(
        corpus::parse_case(&v, f).is_err(),
        "message without payload.id accepted"
    );
    let mut v = valid_case_json("GC-x");
    v["path"] = json!("warp");
    assert!(
        corpus::parse_case(&v, f).is_err(),
        "unknown path class accepted"
    );

    let dir = tmp_case_dir("loader");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    assert!(matches!(corpus::load_dir(&dir), Err(CorpusError::Empty(_))));
    std::fs::write(dir.join("a.json"), valid_case_json("GC-dup").to_string()).unwrap();
    std::fs::write(
        dir.join("b.json"),
        json!([valid_case_json("GC-dup")]).to_string(),
    )
    .unwrap();
    let dup = corpus::load_dir(&dir);
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(
        matches!(dup, Err(CorpusError::DuplicateId { .. })),
        "duplicate id accepted: {dup:?}"
    );
    assert!(matches!(
        corpus::load_dir(&dir.join("missing")),
        Err(CorpusError::Dir { .. })
    ));
}

/// Id rewriting keeps cross-message references consistent and changes
/// every id; outcome checks catch each kind of mismatch.
#[test]
fn harness_rewrite_and_check() {
    let map: BTreeMap<String, String> = [("A".to_string(), "X".to_string())].into();
    let v = json!({"payload": {"id": "A", "reply_to": "A", "body": "A peti", "n": 1}});
    let w = runner::rewrite(&v, &map);
    assert_eq!(w["payload"]["id"], "X");
    assert_eq!(w["payload"]["reply_to"], "X");
    assert_eq!(
        w["payload"]["body"], "A peti",
        "only exact id strings change"
    );

    let case = corpus::parse_case(&valid_case_json("GC-x"), Path::new("c.json")).unwrap();
    let ok = CaseOutcome {
        bridge_statuses: vec![202],
        ..CaseOutcome::default()
    };
    assert!(runner::check(&case.expect, &ok).is_empty());
    let mut bad = ok.clone();
    bad.trades = 1;
    bad.writes = 1;
    assert_eq!(
        runner::check(&case.expect, &bad).len(),
        2,
        "write + trade on a zero-write case"
    );
    let mut bad = ok.clone();
    bad.bridge_statuses = vec![500];
    assert_eq!(runner::check(&case.expect, &bad).len(), 1);
    let mut bad = ok;
    bad.sends.push(
        super::stub::parse_record(&json!({
            "seq": 1, "kind": "reaction", "path": "/message/X/reaction",
            "fields": {"message_id": "X", "phone": "919800000001", "emoji": EYES},
            "message_id": "3EB0", "received_at": "2026-11-27T10:00:00.456Z"
        }))
        .unwrap(),
    );
    assert_eq!(
        runner::check(&case.expect, &bad).len(),
        1,
        "unexpected 👀 not flagged"
    );
}

/// Timing maths: ISO parsing, ordering, virtual latency and percentiles.
#[test]
fn harness_timing_record_and_percentiles() {
    let t0 = timing::parse_iso_utc_micros("2026-11-27T10:00:00.123Z").unwrap();
    let t7 = timing::parse_iso_utc_micros("2026-11-27T10:00:01.456Z").unwrap();
    assert_eq!(t7 - t0, 1_333_000);
    assert_eq!(
        timing::parse_iso_utc_micros("1970-01-01T00:00:00Z"),
        Some(0)
    );
    assert_eq!(
        timing::parse_iso_utc_micros("2026-11-27T10:00:00+00:00"),
        t0.checked_sub(123_000)
    );
    assert!(timing::parse_iso_utc_micros("2026-13-01T00:00:00Z").is_none());
    assert!(timing::parse_iso_utc_micros("2026-11-27 10:00:00Z").is_none());
    let mut rec = TimingRecord {
        t: [Some(t0), None, None, None, None, None, None, Some(t7)],
        fake_advance_ms: 2_000,
        ..TimingRecord::default()
    };
    assert!(rec.is_ordered());
    assert_eq!(rec.reply_latency_ms(), Some(3_333));
    rec.t[1] = Some(t7 + 1);
    assert!(!rec.is_ordered());
    let v: Vec<u64> = (1..=100).collect();
    assert_eq!(timing::percentile(&v, 50), Some(50));
    assert_eq!(timing::percentile(&v, 95), Some(95));
    assert_eq!(timing::percentile(&v, 100), Some(100));
    assert_eq!(timing::percentile::<u64>(&[], 95), None);
}

/// With nothing listening, the stub client and the runner return errors;
/// nothing is treated as a pass or a skip.
#[test]
fn harness_unreachable_stack_is_an_error() {
    let stub = Stub::new(unbound_addr(), Duration::from_millis(300));
    assert!(stub.healthz().is_err());
    assert!(stub.sends().is_err());
    assert!(stub.webhook(&json!({"event": "message"})).is_err());
    assert!(stub.webhook(&json!("not an object")).is_err());
    assert!(
        clock::raw(
            unbound_addr(),
            "x",
            &json!({"advance_ms": 1}),
            Duration::from_millis(300)
        )
        .is_err()
    );
    let p = addrs::golden_booking_dir();
    assert!(p.ends_with(Path::new("tests").join("golden").join("booking")));
}
