//! U2.22 tests (issue #161): AT-NFR-1-a, AT-NFR-4-a, the smoke test, and
//! edge cases. Corpus tests read `tests/golden/booking` (U2.21) and run in
//! the gate. Stack tests need `docker compose -f compose.test.yml up -d
//! --wait`; `factory/checks.sh` starts no stack, so they carry
//! `#[ignore = "needs compose.test.yml stack (U2.00 PC run)"]` (like
//! `stack::tests::stack_live_health`) and run with `--include-ignored` on
//! the PC. When run, a missing stack or corpus fails with the reason; they
//! never skip. The `harness_*` tests check the harness itself.
//!
//! CR-170 (D-650): the stack tests run with each case's `given` honoured
//! (once-per-process seed, superuser isolation per case, the clocks set
//! from each message's timestamp; see `runner.rs`), and the DB address can
//! come from `TOOLAAH_REPLAY_DB_ADDR`. `replay_corpus_twice_same_result`
//! replays the corpus twice with one runner. The `harness_given_*`,
//! `harness_db_addr_*` and `harness_seed_*` tests check the `given` loader,
//! the address override and the seed without a stack; none of them mutates
//! the process env (the crate forbids `unsafe`).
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
use super::corpus::{self, CorpusError, Given, GoldenCase, PathClass, SeedBar};
use super::runner::{self, CaseOutcome, Config, EYES, Runner, THUMBS_UP};
use super::seed;
use crate::booking_post::ops::Cmd;
use crate::notes::api::{DEFAULT_ISSUER_SQL, RESTART_SERVICES, SEED_SQL};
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
    println!(
        "NFR-1 reply p95 {} ms, max {} ms, n {}",
        timing::percentile(&all, 95).unwrap_or(0),
        all.iter().max().copied().unwrap_or(0),
        all.len()
    );
    for (path, v) in &by_path {
        println!(
            "NFR-1 {path:?} p95 {} ms, max {} ms, n {} (deadline {} ms)",
            timing::percentile(v, 95).unwrap_or(0),
            v.iter().max().copied().unwrap_or(0),
            v.len(),
            path.deadline_ms()
        );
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
    println!(
        "full golden set wall {} ms, {} cases (budget {} ms)",
        took.as_millis(),
        cases.len(),
        timing::FULL_SET_BUDGET.as_millis()
    );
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
    // CR-187 (D-667): the latency is max(wall, fake), not their sum. While
    // core works on a claim the fake clock follows real time, so both terms
    // measure the same interval; the old sum (3_333) counted it twice.
    assert_eq!(rec.reply_latency_ms(), Some(2_000));
    rec.fake_advance_ms = 500;
    assert_eq!(rec.reply_latency_ms(), Some(1_333));
    rec.fake_advance_ms = 2_000;
    rec.t[1] = Some(t7 + 1);
    assert!(!rec.is_ordered());
    let v: Vec<u64> = (1..=100).collect();
    assert_eq!(timing::percentile(&v, 50), Some(50));
    assert_eq!(timing::percentile(&v, 95), Some(95));
    assert_eq!(timing::percentile(&v, 100), Some(100));
    assert_eq!(timing::percentile::<u64>(&[], 95), None);
}

// ---------- CR-187 (D-667): count each millisecond once ----------

/// One simulated `replay_message` poll loop. `phase` gives the phase of
/// each poll; `replied(advanced)` says whether the reply (t7) is visible
/// now. It advances by [`timing::fake_step_ms`] exactly as the runner does
/// (real time read only through `Stopwatch`, the sub-ms remainder carried)
/// and returns the finished record.
fn simulate_poll_loop(
    cfg: &Config,
    phase: timing::PollPhase,
    mut replied: impl FnMut(u64) -> bool,
) -> TimingRecord {
    let sw = Stopwatch::new();
    let start = sw.now();
    let mut rec = TimingRecord {
        case_id: "CR-187".into(),
        msg_id: "SIM".into(),
        ..TimingRecord::default()
    };
    rec.t[0] = Some(sw.wall_micros());
    let mut last = sw.now();
    let mut advanced: u64 = 0;
    loop {
        if replied(advanced) {
            rec.t[7] = Some(sw.wall_micros());
            rec.fake_advance_ms = advanced;
            break;
        }
        let now = sw.now();
        let ms = timing::fake_step_ms(phase, now.saturating_sub(last), cfg.step_ms);
        if phase == timing::PollPhase::InProgress {
            last += Duration::from_millis(ms);
        } else {
            last = now;
        }
        advanced += ms;
        assert!(
            sw.now().saturating_sub(start) < Duration::from_secs(20),
            "simulated poll loop ran 20 s real without a reply"
        );
        std::thread::sleep(cfg.poll_pause);
    }
    rec
}

fn wall_ms(rec: &TimingRecord) -> u64 {
    u64::try_from((rec.t[7].unwrap() - rec.t[0].unwrap()).max(0) / 1_000).unwrap()
}

/// Requirement 4: a mock provider that answers after 800 ms of real time,
/// polled in the `IN_PROGRESS` phase with `Config::default()`'s
/// `poll_pause` and `step_ms`, is counted once (>= 800, < 1600), and the
/// fake advance is at most the wall delta plus one step.
#[test]
fn harness_cr187_mock_provider_800ms_real_wait_counted_once() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let cfg = Config::default();
    let done = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&done);
    let provider = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(800));
        flag.store(true, Ordering::SeqCst);
    });
    let rec = simulate_poll_loop(&cfg, timing::PollPhase::InProgress, |_| {
        done.load(Ordering::SeqCst)
    });
    provider.join().unwrap();
    let wall = wall_ms(&rec);
    let lat = rec.reply_latency_ms().unwrap();
    assert!(lat >= 800, "800 ms provider wait reported as {lat} ms");
    assert!(
        lat < 1_600,
        "800 ms provider wait reported as {lat} ms (wall {wall}, fake {}): counted twice",
        rec.fake_advance_ms
    );
    assert!(
        rec.fake_advance_ms <= wall + cfg.step_ms,
        "fake advance {} ms > wall {wall} ms + one step {} ms",
        rec.fake_advance_ms,
        cfg.step_ms
    );
}

/// Requirement 5 and 3: a core timer that fires only on fake time (2000 ms,
/// no claim row yet, so the fixed `step_ms` phase) still raises the latency
/// to at least 2000 ms although almost no real time passed.
#[test]
fn harness_cr187_fake_only_timer_2000ms_still_counted() {
    let cfg = Config::default();
    let rec = simulate_poll_loop(&cfg, timing::PollPhase::NoClaim, |adv| adv >= 2_000);
    let wall = wall_ms(&rec);
    assert!(
        wall < 2_000,
        "the fake-only timer must not wait in real time (wall {wall} ms)"
    );
    assert_eq!(rec.fake_advance_ms, 2_000, "8 fixed steps of 250 ms");
    let lat = rec.reply_latency_ms().unwrap();
    assert!(lat >= 2_000, "fake-only 2000 ms timer reported as {lat} ms");
}

/// Requirement 1: the helper's rule per phase. `IN_PROGRESS` before t7
/// tracks real time 1:1 (whole ms); no claim row and t7 seen use `step_ms`
/// whatever the real time was.
#[test]
fn harness_cr187_fake_step_rule_per_phase() {
    use timing::PollPhase::{InProgress, NoClaim, Replied};
    let ms = Duration::from_millis;
    assert_eq!(timing::fake_step_ms(InProgress, ms(37), 250), 37);
    assert_eq!(timing::fake_step_ms(InProgress, ms(800), 250), 800);
    assert_eq!(timing::fake_step_ms(InProgress, ms(1_234), 250), 1_234);
    assert_eq!(timing::fake_step_ms(InProgress, Duration::ZERO, 250), 0);
    assert_eq!(
        timing::fake_step_ms(InProgress, Duration::from_micros(20_999), 250),
        20,
        "whole ms only; the remainder is carried by the caller"
    );
    assert_eq!(timing::fake_step_ms(NoClaim, ms(37), 250), 250);
    assert_eq!(timing::fake_step_ms(NoClaim, ms(5_000), 250), 250);
    assert_eq!(timing::fake_step_ms(NoClaim, Duration::ZERO, 250), 250);
    assert_eq!(timing::fake_step_ms(Replied, ms(37), 250), 250);
    assert_eq!(timing::fake_step_ms(Replied, ms(5_000), 250), 250);
    assert_eq!(timing::fake_step_ms(NoClaim, ms(37), 100), 100);
}

/// Requirement 2: `max`, never the sum, and `None` without both points; a
/// t7 before t0 has a zero wall term, so the fake term is the latency.
#[test]
fn harness_cr187_reply_latency_max_edges() {
    let rec = |t0: Option<i64>, t7: Option<i64>, fake: u64| TimingRecord {
        t: [t0, None, None, None, None, None, None, t7],
        fake_advance_ms: fake,
        ..TimingRecord::default()
    };
    let t0 = 1_000_000_000_i64;
    assert_eq!(rec(None, Some(t0), 500).reply_latency_ms(), None);
    assert_eq!(rec(Some(t0), None, 500).reply_latency_ms(), None);
    assert_eq!(rec(None, None, 0).reply_latency_ms(), None);
    assert_eq!(rec(Some(t0), Some(t0), 0).reply_latency_ms(), Some(0));
    assert_eq!(rec(Some(t0), Some(t0 + 800_000), 800).reply_latency_ms(), Some(800));
    assert_eq!(rec(Some(t0), Some(t0 + 800_000), 0).reply_latency_ms(), Some(800));
    assert_eq!(rec(Some(t0), Some(t0), 2_000).reply_latency_ms(), Some(2_000));
    assert_eq!(rec(Some(t0), Some(t0 + 799_999), 0).reply_latency_ms(), Some(799));
    assert_eq!(rec(Some(t0), Some(t0 - 5_000_000), 300).reply_latency_ms(), Some(300));
    assert_eq!(
        rec(Some(t0), Some(t0 + 9_500_000), 9_250).reply_latency_ms(),
        Some(9_500),
        "the D-667 shape: 9.5 s wall + 9.25 s fake is one 9.5 s wait"
    );
}

/// Acceptance 2 and 6 and Requirement 2's docs: no sum in `timing.rs`, no
/// fixed-step advance in `runner.rs`, the runner advances by the helper,
/// and both module docs cite CR-187 / D-667.
#[test]
fn harness_cr187_source_counts_once() {
    let timing_src = include_str!("timing.rs");
    let runner_src = include_str!("runner.rs");
    assert!(!timing_src.contains("wall + self.fake_advance_ms"));
    let body = timing_src
        .split("fn reply_latency_ms")
        .nth(1)
        .and_then(|s| s.split("\n    }\n").next())
        .expect("reply_latency_ms in timing.rs");
    assert!(body.contains("max("), "reply_latency_ms must use max: {body}");
    assert!(!body.contains(" + "), "reply_latency_ms must not add: {body}");
    assert!(!runner_src.contains("advance_ms(self.cfg.step_ms)"));
    assert!(runner_src.contains("fake_step_ms("), "runner must use the timing.rs helper");
    assert!(!timing_src.contains("STUB"), "the red-run stub is gone");
    assert!(
        !timing_src.contains("Added to t7 - t0"),
        "the fake_advance_ms doc still describes the sum"
    );
    for (name, src) in [("timing.rs", timing_src), ("runner.rs", runner_src)] {
        let module_doc: String = src
            .lines()
            .take_while(|l| l.starts_with("//!") || l.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            module_doc.contains("CR-187") && module_doc.contains("D-667"),
            "{name} module doc must cite CR-187 / D-667"
        );
    }
    for forbidden in ["Instant::now", "SystemTime::now"] {
        assert!(!timing_src.contains(forbidden) && !runner_src.contains(forbidden));
    }
}

/// Out of scope / Acceptance 5: no threshold, budget or `Config` default
/// moved.
#[test]
fn harness_cr187_thresholds_and_config_unchanged() {
    assert_eq!(timing::DEADLINE_CODE_MS, 6_000);
    assert_eq!(timing::DEADLINE_CLOUD_MS, 8_000);
    assert_eq!(timing::DEADLINE_FILE_MS, 15_000);
    assert_eq!(timing::MAX_REPLY_MS, 60_000);
    assert_eq!(timing::OVERHEAD_P50, Duration::from_millis(5));
    assert_eq!(timing::OVERHEAD_P99, Duration::from_millis(20));
    assert_eq!(timing::OVERHEAD_MAX, Duration::from_millis(50));
    assert_eq!(timing::FULL_SET_BUDGET, Duration::from_secs(300));
    let c = Config::default();
    assert_eq!(c.poll_pause, Duration::from_millis(20));
    assert_eq!(c.step_ms, 250);
    assert_eq!(c.max_fake_ms, 63_000);
    assert_eq!(c.no_claim_settle_ms, 10_000);
    assert_eq!(c.grace_polls, 50);
    assert_eq!(c.max_real, Duration::from_secs(30));
}

/// Requirement 7: `at_nfr_1_a` prints the overall p95 / max / n line and one
/// p95 line per path class, before its assertions.
#[test]
fn harness_cr187_at_nfr_1_a_prints_p95() {
    let src = include_str!("tests.rs");
    let body = src
        .split("\nfn at_nfr_1_a() {")
        .nth(1)
        .and_then(|s| s.split("\n}\n").next())
        .expect("at_nfr_1_a in tests.rs");
    let first_print = body.find("\"NFR-1 reply p95 ").expect("overall p95 println");
    assert!(
        body[..first_print].trim_end().ends_with("println!("),
        "the NFR-1 reply p95 line is a println!"
    );
    let first_assert_on_p95 = body.find("p95 <= timing::DEADLINE_CLOUD_MS").unwrap();
    assert!(first_print < first_assert_on_p95, "p95 is printed before it is asserted");
    assert!(body[first_print..].contains("max "), "the line has the max");
    assert!(body[first_print..].contains(" n "), "the line has the count");
    assert!(
        body.matches("println!(").count() >= 2,
        "one more println for the per-path p95"
    );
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

// ---------- CR-170: run twice (stack) ----------

/// The reply text core sends for an NFR-25 duplicate hold.
const REPEAT_REPLY: &str = "repeat of an earlier trade";

/// What must not change between two replays of the same case.
fn comparable(c: &GoldenCase, o: &CaseOutcome) -> (Vec<String>, u64, u64, bool, bool) {
    let replies = o.replies();
    let reply_ok = match &c.expect.reply_re {
        Some(re) => replies.iter().any(|r| re.is_match(r)),
        None => !replies.is_empty(),
    };
    (
        runner::check(&c.expect, o),
        o.writes,
        o.asks,
        o.has_reaction(EYES),
        reply_ok,
    )
}

/// CR-170 acceptance: each case replayed twice in one process (one
/// runner) gives the same result, and no reply in either run is a
/// "repeat of an earlier trade" duplicate hold.
#[test]
#[ignore = "needs compose.test.yml stack (U2.00 PC run)"]
fn replay_corpus_twice_same_result() {
    let cases = corpus_or_fail();
    let mut r = runner();
    let first = replay_all(&mut r, &cases);
    let second = replay_all(&mut r, &cases);
    let mut bad = Vec::new();
    for ((c, a), b) in cases.iter().zip(&first).zip(&second) {
        let (ca, cb) = (comparable(c, a), comparable(c, b));
        if ca != cb {
            bad.push(format!("{}: run 1 {ca:?} != run 2 {cb:?}", c.id));
        }
        for (run, o) in [(1, a), (2, b)] {
            let n = o
                .replies()
                .iter()
                .filter(|t| t.to_lowercase().contains(REPEAT_REPLY))
                .count();
            if n > 0 {
                bad.push(format!("{}: run {run}: {n} \"{REPEAT_REPLY}\" reply(ies)", c.id));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "{} difference(s) between two replays:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

// ---------- CR-170 harness self-tests (no stack) ----------

fn case_with_given(given: Value) -> Value {
    let mut v = valid_case_json("GC-g");
    v["given"] = given;
    v
}

fn given_field_err(given: Value) -> (&'static str, String) {
    match corpus::parse_case(&case_with_given(given.clone()), Path::new("g.json")) {
        Err(CorpusError::Field { field, why, .. }) => (field, why),
        other => panic!("given {given}: want a Field error, got {other:?}"),
    }
}

/// Every `given` key loads into `Given`.
#[test]
fn harness_given_loads_each_key() {
    let v = case_with_given(json!({
        "isolated": true,
        "clock_from_msg_ts": true,
        "seed_bars": [{"bar_no": "004647", "net_kg": "30.0351"}, {"bar_no": "7", "net_kg": "30"}],
        "alloc_run_after": true,
        "party_tds": {"AMS": "0.05%", "JJPL": "1%"},
        "no_prior_trade_for": "CHINTAMANI"
    }));
    let c = corpus::parse_case(&v, Path::new("g.json")).unwrap();
    assert!(c.given.isolated);
    assert!(c.given.clock_from_msg_ts);
    assert!(c.given.alloc_run_after);
    assert_eq!(
        c.given.seed_bars,
        vec![
            SeedBar {
                bar_no: "004647".into(),
                net_kg: "30.0351".into()
            },
            SeedBar {
                bar_no: "7".into(),
                net_kg: "30".into()
            }
        ],
        "bar_no keeps its leading zeros"
    );
    assert_eq!(c.given.party_tds.get("AMS").map(String::as_str), Some("0.05%"));
    assert_eq!(c.given.party_tds.get("JJPL").map(String::as_str), Some("1%"));
    assert_eq!(c.given.no_prior_trade_for.as_deref(), Some("CHINTAMANI"));

    for (key, val) in [
        ("isolated", json!(true)),
        ("clock_from_msg_ts", json!(true)),
        ("alloc_run_after", json!(true)),
        ("no_prior_trade_for", json!("AMS")),
        ("party_tds", json!({"AMS": "0.05%"})),
        ("seed_bars", json!([{"bar_no": "1", "net_kg": "1.5"}])),
    ] {
        let mut g = serde_json::Map::new();
        g.insert(key.to_string(), val);
        let c = corpus::parse_case(&case_with_given(Value::Object(g)), Path::new("g.json"))
            .unwrap_or_else(|e| panic!("given with only {key}: {e}"));
        assert_ne!(c.given, Given::default(), "given.{key} was dropped");
    }
}

/// A missing or `null` `given` (or a `null` key) is the default.
#[test]
fn harness_given_absent_or_null_is_default() {
    let c = corpus::parse_case(&valid_case_json("GC-g"), Path::new("g.json")).unwrap();
    assert_eq!(c.given, Given::default());
    let c = corpus::parse_case(&case_with_given(Value::Null), Path::new("g.json")).unwrap();
    assert_eq!(c.given, Given::default());
    let c = corpus::parse_case(&case_with_given(json!({})), Path::new("g.json")).unwrap();
    assert_eq!(c.given, Given::default());
    let c = corpus::parse_case(
        &case_with_given(json!({"isolated": null, "seed_bars": null, "party_tds": null, "no_prior_trade_for": null})),
        Path::new("g.json"),
    )
    .unwrap();
    assert_eq!(c.given, Given::default());
    let d = Given::default();
    assert!(!d.isolated && !d.clock_from_msg_ts && !d.alloc_run_after);
    assert!(d.seed_bars.is_empty() && d.party_tds.is_empty() && d.no_prior_trade_for.is_none());
}

/// `given` fails closed: not an object, a wrong type, an unknown key, a
/// bad `net_kg` and a bad `party_tds` rate are each a `Field` error that
/// names `given` or `given.<key>`.
#[test]
fn harness_given_fails_closed() {
    // Spec acceptance 2.
    assert_eq!(given_field_err(json!({"isolated": "yes"})).0, "given.isolated");
    let (f, why) = given_field_err(json!({"bogus": true}));
    assert_eq!(f, "given");
    assert!(why.contains("bogus"), "unknown key not named: {why}");
    assert_eq!(given_field_err(json!({"party_tds": {"AMS": "5"}})).0, "given.party_tds");

    let cases: Vec<(Value, &str)> = vec![
        (json!(true), "given"),
        (json!("isolated"), "given"),
        (json!([{"isolated": true}]), "given"),
        (json!(1), "given"),
        (json!({"clock_from_msg_ts": 1}), "given.clock_from_msg_ts"),
        (json!({"alloc_run_after": "true"}), "given.alloc_run_after"),
        (json!({"seed_bars": {"bar_no": "1", "net_kg": "30"}}), "given.seed_bars"),
        (json!({"seed_bars": ["004647"]}), "given.seed_bars"),
        (json!({"seed_bars": [{"bar_no": "1", "net_kg": 30.0351}]}), "given.seed_bars"),
        (json!({"seed_bars": [{"bar_no": "1", "net_kg": "thirty"}]}), "given.seed_bars"),
        (json!({"seed_bars": [{"bar_no": "1", "net_kg": "-30"}]}), "given.seed_bars"),
        (json!({"seed_bars": [{"bar_no": "1", "net_kg": "3e1"}]}), "given.seed_bars"),
        (json!({"seed_bars": [{"bar_no": "1", "net_kg": ""}]}), "given.seed_bars"),
        (json!({"seed_bars": [{"bar_no": "1"}]}), "given.seed_bars"),
        (json!({"seed_bars": [{"net_kg": "30"}]}), "given.seed_bars"),
        (json!({"seed_bars": [{"bar_no": 4647, "net_kg": "30"}]}), "given.seed_bars"),
        (json!({"seed_bars": [{"bar_no": "1", "net_kg": "30", "x": 1}]}), "given.seed_bars"),
        (json!({"party_tds": ["AMS", "0.05%"]}), "given.party_tds"),
        (json!({"party_tds": {"AMS": 0.05}}), "given.party_tds"),
        (json!({"party_tds": {"AMS": "0.05"}}), "given.party_tds"),
        (json!({"party_tds": {"AMS": "%"}}), "given.party_tds"),
        (json!({"party_tds": {"AMS": "abc%"}}), "given.party_tds"),
        (json!({"party_tds": {"AMS": "-1%"}}), "given.party_tds"),
        (json!({"party_tds": {"AMS": "0.005%"}}), "given.party_tds"),
        (json!({"no_prior_trade_for": ["CHINTAMANI"]}), "given.no_prior_trade_for"),
        (json!({"no_prior_trade_for": true}), "given.no_prior_trade_for"),
        (json!({"no_prior_trade_for": ""}), "given.no_prior_trade_for"),
    ];
    for (g, want) in cases {
        let (f, _) = given_field_err(g.clone());
        assert_eq!(f, want, "given {g}");
    }
}

/// The real corpus loads all 18 cases with their `given` (spec acceptance 3).
#[test]
fn harness_given_real_corpus() {
    let cases = corpus_or_fail();
    assert_eq!(cases.len(), 18, "golden booking cases");
    let by = |id: &str| {
        cases
            .iter()
            .find(|c| c.id == id)
            .unwrap_or_else(|| panic!("{id} missing"))
    };
    for c in &cases {
        assert!(c.given.isolated, "{}: given.isolated", c.id);
        assert!(c.given.clock_from_msg_ts, "{}: given.clock_from_msg_ts", c.id);
        for m in &c.messages {
            let ts = corpus::msg_timestamp(m)
                .unwrap_or_else(|| panic!("{}: message without payload.timestamp", c.id));
            assert!(
                timing::parse_iso_utc_micros(ts).is_some(),
                "{}: timestamp is not RFC 3339 UTC",
                c.id
            );
        }
    }
    let a = by("GC-04a");
    assert_eq!(a.given.seed_bars.len(), 2, "GC-04a seed_bars");
    assert!(a.given.alloc_run_after, "GC-04a alloc_run_after");
    assert_eq!(
        a.given
            .seed_bars
            .iter()
            .map(|b| corpus::kg_to_e4(&b.net_kg).unwrap())
            .collect::<Vec<_>>(),
        vec![300_351, 300_422]
    );
    assert_eq!(
        by("GC-01i").given.party_tds.get("AMS").map(String::as_str),
        Some("0.05%")
    );
    for id in ["GC-03a", "GC-04b"] {
        assert_eq!(
            by(id).given.no_prior_trade_for.as_deref(),
            Some("CHINTAMANI"),
            "{id}"
        );
    }
    for c in cases.iter().filter(|c| c.id != "GC-04a") {
        assert!(c.given.seed_bars.is_empty() && !c.given.alloc_run_after, "{}", c.id);
    }
}

/// Decimal helpers: kg to 1e-4 and TDS percent to basis points.
#[test]
fn harness_given_kg_and_tds_units() {
    assert_eq!(corpus::kg_to_e4("30.0351"), Ok(300_351));
    assert_eq!(corpus::kg_to_e4("30"), Ok(300_000));
    assert_eq!(corpus::kg_to_e4("0.5"), Ok(5_000));
    for bad in ["", ".5", "30.", "30.00001", "-1", "+1", "1e3", " 30", "30,1", "0", "0.0000"] {
        assert!(corpus::kg_to_e4(bad).is_err(), "kg {bad:?} accepted");
    }
    assert_eq!(corpus::tds_rate_bp("0.05%"), Ok(5));
    assert_eq!(corpus::tds_rate_bp("0.1%"), Ok(10));
    assert_eq!(corpus::tds_rate_bp("1%"), Ok(100));
    assert_eq!(corpus::tds_rate_bp("0.050%"), Ok(5));
    assert_eq!(corpus::tds_rate_bp("0%"), Ok(0));
    for bad in ["0.05", "5", "%", "0.005%", "-1%", "abc%", "0.05 %", "101%", ""] {
        assert!(corpus::tds_rate_bp(bad).is_err(), "rate {bad:?} accepted");
    }
}

/// `db_addr_from`: unset and empty give the `SERVICES` primary, a valid
/// `ip:port` is used as given, anything else is an error (acceptance 4).
#[test]
fn harness_db_addr_from_override() {
    let dflt: SocketAddr = "127.0.0.1:55432".parse().unwrap();
    assert_eq!(addrs::db_addr_from(None), Ok(dflt));
    assert_eq!(addrs::db_addr_from(Some("")), Ok(dflt));
    assert_eq!(addrs::db_addr_from(Some("  ")), Ok(dflt));
    assert_eq!(
        addrs::db_addr_from(Some("172.18.0.2:5432")),
        Ok("172.18.0.2:5432".parse().unwrap())
    );
    assert_eq!(
        addrs::db_addr_from(Some("[::1]:5432")),
        Ok("[::1]:5432".parse().unwrap())
    );
    for bad in ["nope", "172.18.0.2", "172.18.0.2:", "localhost:5432", "1.2.3.4:99999", ":5432"] {
        assert!(
            addrs::db_addr_from(Some(bad)).is_err(),
            "{bad:?} must be an error, not a fallback"
        );
    }
    assert_eq!(addrs::DB_ADDR_ENV, "TOOLAAH_REPLAY_DB_ADDR");
    // The fixed table is untouched (at_nfr_4_a still checks it).
    assert_eq!(addrs::host_addr(addrs::POSTGRES), Some(dflt));
}

/// `seed.toml` parses fail-closed: the real file has 8 parties, AMS at
/// 5 bp; a bad rate, an unknown key, a bad role and a repeated alias fail.
#[test]
fn harness_seed_toml_parse() {
    let parties = seed::load_seed_parties().unwrap();
    assert_eq!(parties.len(), 8);
    let ams = parties.iter().find(|p| p.name == "AMS").unwrap();
    assert_eq!(ams.tds_rate_bp, Some(5));
    assert_eq!(ams.roles, vec!["supplier".to_string()]);
    let jjpl = parties.iter().find(|p| p.name == "JJPL").unwrap();
    assert_eq!(jjpl.roles, vec!["client".to_string(), "supplier".to_string()]);
    let chin = parties.iter().find(|p| p.name == "CHINTAMANI").unwrap();
    assert_eq!(chin.roles, vec!["client".to_string()], "default role");
    assert_eq!(chin.tds_rate_bp, None);
    assert!(
        parties.iter().all(|p| p.aliases.iter().all(|a| *a == a.to_lowercase())),
        "aliases are lowercased"
    );
    assert_eq!(
        parties.iter().find(|p| p.is_supplier()).map(|p| p.name.as_str()),
        Some("JJPL"),
        "first supplier in file order"
    );

    let one = |extra: &str| format!("[[party]]\nname = \"X\"\naliases = [\"x\"]\n{extra}");
    assert_eq!(
        seed::parse_seed_toml(&one("tds_rate = \"0.1%\"")).unwrap()[0].tds_rate_bp,
        Some(10)
    );
    assert_eq!(
        seed::parse_seed_toml("[[party]]\nname = \"X\"\naliases = [\"Mixed Case\"]\n").unwrap()[0]
            .aliases,
        vec!["mixed case".to_string()]
    );
    for bad in [
        one("tds_rate = \"0.05\""),
        one("tds_rate = \"five%\""),
        one("tds_rate = 0.05"),
        one("role = [\"broker\"]"),
        one("role = \"client\""),
        one("gstin = \"X\""),
        format!("{}{}", one(""), one("")),
        format!("{}[[party]]\nname = \"Y\"\naliases = [\"X\"]\n", one("")),
        "[[party]]\nname = \"\"\naliases = [\"x\"]\n".to_string(),
        "[[party]]\naliases = [\"x\"]\n".to_string(),
        "not toml = = =".to_string(),
        String::new(),
    ] {
        assert!(seed::parse_seed_toml(&bad).is_err(), "seed.toml accepted:\n{bad}");
    }
}

/// Party upsert SQL: matched by name, deterministic code under `U322 LKS`,
/// lowercased aliases, roles, TDS in bp, and an alias owned by another
/// party is an error naming the alias. Quotes are escaped.
#[test]
fn harness_seed_party_upsert_sql() {
    let parties = seed::load_seed_parties().unwrap();
    let ams = parties.iter().find(|p| p.name == "AMS").unwrap();
    let sql = seed::party_upsert_sql(ams).unwrap();
    assert!(sql.contains("display_name = 'AMS'"));
    assert!(sql.contains("'U322 LKS'"));
    assert!(sql.contains("'GC-AMS'"));
    assert!(sql.contains("tds_rate_bp = 5"));
    assert!(sql.contains("'supplier'") && !sql.contains("'client'"));
    assert!(sql.contains("alias_norm = 'ams'"));
    assert!(sql.contains("raise exception"), "alias conflict must raise");
    let low = sql.to_lowercase();
    for forbidden in ["delete ", "truncate", "grant ", "revoke ", "drop "] {
        assert!(!low.contains(forbidden), "party upsert has {forbidden:?}");
    }
    let chin = parties.iter().find(|p| p.name == "CHINTAMANI").unwrap();
    assert!(
        !seed::party_upsert_sql(chin).unwrap().contains("tds_rate_bp ="),
        "no tds_rate in seed.toml keeps the DB rate"
    );
    assert_eq!(seed::party_code("PAREKH BROTHERS RAJKOT"), "GC-PAREKH-BROTHERS-RAJKOT");
    assert_eq!(seed::party_code("shyam  bullion"), "GC-SHYAM-BULLION");
    assert_eq!(seed::party_code("AMS"), seed::party_code("AMS"));
    let q = seed::SeedParty {
        name: "O'BRIEN".into(),
        aliases: vec!["o'brien".into()],
        roles: vec!["client".into()],
        tds_rate_bp: None,
    };
    let sql = seed::party_upsert_sql(&q).unwrap();
    assert!(sql.contains("'O''BRIEN'") && sql.contains("'o''brien'"));
    assert!(seed::sql_str("a\\b").is_err());
}

/// The `fr60_bullion_jid` insert holds the corpus group as a JSON string,
/// is guarded on the latest version and reports whether it added a row.
#[test]
fn harness_seed_bullion_jid_sql() {
    assert_eq!(seed::CORPUS_GROUP_JID, "120363000000000000@g.us");
    let sql = seed::bullion_jid_sql();
    assert!(sql.contains("'fr60_bullion_jid'"));
    assert!(sql.contains("120363000000000000@g.us"));
    assert!(sql.contains("to_jsonb("), "value must be a JSON string");
    assert!(sql.contains("order by ver desc limit 1"), "guarded on the latest version");
    assert!(sql.contains("returning"));
    assert_eq!(seed::row_added("x", ""), Ok(false));
    assert_eq!(seed::row_added("x", "\n \n"), Ok(false));
    assert_eq!(seed::row_added("x", "2\n"), Ok(true));
    assert!(seed::row_added("x", "0\n").is_err());
    assert!(seed::row_added("x", "abc\n").is_err());
    assert!(seed::row_added("x", "2\n3\n").is_err());
}

fn psql_sql(cmd: &Cmd) -> Option<&str> {
    let a = &cmd.args;
    (a.iter().any(|x| x == "psql") && a.len() >= 2 && a[a.len() - 2] == "-c")
        .then(|| a[a.len() - 1].as_str())
}

/// Runs `seed_steps` with fake `run`/`wait`; returns labelled steps.
fn fake_seed(jid_out: &str, issuer_out: &str) -> (Result<seed::SeedReport, String>, Vec<String>) {
    let parties = seed::load_seed_parties().unwrap();
    let log = std::cell::RefCell::new(Vec::<String>::new());
    let res = seed::seed_steps(
        &parties,
        |cmd| {
            let label = match psql_sql(cmd) {
                Some(s) if s == SEED_SQL => "seed_sql".to_string(),
                Some(s) if s == DEFAULT_ISSUER_SQL => "default_issuer".to_string(),
                Some(s) if s.contains("fr60_bullion_jid") => "bullion_jid".to_string(),
                Some(s) if s.contains("party_alias") => "party".to_string(),
                Some(_) => "other_sql".to_string(),
                None => format!("cmd {}", cmd.args.join(" ")),
            };
            let out = match label.as_str() {
                "bullion_jid" => jid_out.to_string(),
                "default_issuer" => issuer_out.to_string(),
                _ => String::new(),
            };
            log.borrow_mut().push(label);
            Ok(out)
        },
        |svc| {
            log.borrow_mut().push(format!("wait {svc}"));
            Ok(())
        },
    );
    (res, log.into_inner())
}

/// Seed order (acceptance 5): `SEED_SQL`, the 8 party upserts,
/// `fr60_bullion_jid`, `DEFAULT_ISSUER_SQL`, then restarts of core,
/// bridge and AI adapter in that order only when a setting row was added.
#[test]
fn harness_seed_steps_order_restarts_only_when_added() {
    let (res, log) = fake_seed("2\n", "1\n");
    let rep = res.unwrap();
    assert_eq!(rep.parties, 8);
    assert!(rep.jid_added && rep.issuer_added);
    assert_eq!(
        rep.restarted,
        RESTART_SERVICES.iter().map(|s| s.to_string()).collect::<Vec<_>>()
    );
    let mut want: Vec<String> = vec!["seed_sql".into()];
    want.extend(std::iter::repeat_n("party".to_string(), 8));
    want.push("bullion_jid".into());
    want.push("default_issuer".into());
    for svc in RESTART_SERVICES {
        want.push(format!("cmd compose -f compose.test.yml restart {svc}"));
        want.push(format!("cmd compose -f compose.test.yml up -d --wait --no-deps {svc}"));
        want.push(format!("wait {svc}"));
    }
    assert_eq!(log, want);
    assert_eq!(
        RESTART_SERVICES,
        ["toolaah-core", "toolaah-wa-bridge", "toolaah-ai-adapter"]
    );

    // Only one of the two settings added: still a restart.
    for (jid, iss) in [("2\n", ""), ("", "1\n")] {
        let (res, log) = fake_seed(jid, iss);
        assert_eq!(res.unwrap().restarted.len(), 3, "jid {jid:?} issuer {iss:?}");
        assert_eq!(log.iter().filter(|l| l.starts_with("wait ")).count(), 3);
    }

    // Nothing added (second run): no restart command and no wait.
    let (res, log) = fake_seed("", "");
    let rep = res.unwrap();
    assert!(!rep.jid_added && !rep.issuer_added && rep.restarted.is_empty());
    assert!(
        log.iter().all(|l| !l.starts_with("cmd ") && !l.starts_with("wait ")),
        "restart without a new setting: {log:?}"
    );
    assert_eq!(log.len(), 11, "seed + 8 parties + jid + issuer: {log:?}");

    // A failing step is an Err that names the seed, never a skip.
    let parties = seed::load_seed_parties().unwrap();
    let err = seed::seed_steps(&parties, |_| Err("boom".to_string()), |_| Ok(())).unwrap_err();
    assert!(err.contains("CR-170") && err.contains("boom"), "{err}");
    let err = seed::seed_steps(
        &parties,
        |cmd| match psql_sql(cmd) {
            Some(s) if s.contains("fr60_bullion_jid") => Ok("x\n".into()),
            _ => Ok(String::new()),
        },
        |_| Ok(()),
    )
    .unwrap_err();
    assert!(err.contains("fr60_bullion_jid"), "{err}");
    let err = seed::seed_steps(
        &parties,
        |cmd| match psql_sql(cmd) {
            Some(s) if s.contains("fr60_bullion_jid") => Ok("2\n".into()),
            _ => Ok(String::new()),
        },
        |svc| Err(format!("{svc} down")),
    )
    .unwrap_err();
    assert!(err.contains("toolaah-core down"), "{err}");
}

/// Isolation touches only its filters: void WA trades of seed parties or
/// replay ids, expire open asks of the given chats, fail stuck replay
/// claims, kill pending sends to the group or a seed party number. No
/// `event` row, no delete, no truncate, no grant.
#[test]
fn harness_seed_isolate_sql_scope() {
    let parties = seed::load_seed_parties().unwrap();
    let chats = vec![
        seed::CORPUS_GROUP_JID.to_string(),
        "919800000131@s.whatsapp.net".to_string(),
    ];
    let sql = seed::isolate_sql(&parties, &chats).unwrap();
    let low = sql.to_lowercase();
    for forbidden in ["event", "delete ", "truncate", "grant ", "revoke ", "drop ", "insert "] {
        assert!(!low.contains(forbidden), "isolation has {forbidden:?}");
    }
    assert!(low.contains("update trade set void = true"));
    assert!(low.contains("source = 'wa'") && low.contains("not void"));
    assert!(low.contains("src_msg_id like 'rpl%'"));
    assert!(low.contains("'chintamani'") && low.contains("'usha jewellers'"));
    assert!(low.contains("update ask set state = 'expired'") && low.contains("state = 'open'"));
    assert!(low.contains("'120363000000000000@g.us'"));
    assert!(low.contains("919800000131@"), "sender chat not covered");
    assert!(low.contains("update msg_claim set state = 'failed'"));
    assert!(low.contains("state = 'in_progress'") && low.contains("'%rpl%'"));
    assert!(low.contains("update outbox set state = 'dead'"));
    assert!(low.contains("state in ('new', 'claimed')"));
    assert!(
        low.contains("kind not in ('booking_post', 'query_escalate')"),
        "guarded outbox kinds must be left alone"
    );
    assert_eq!(low.matches("update ").count(), 4, "exactly four updates");
    assert!(seed::isolate_sql(&parties, &[]).is_err());
    assert!(seed::isolate_sql(&parties, &["x@g.us".to_string()]).is_err());
    assert!(seed::isolate_sql(&[], &chats).is_err());

    let sql = seed::party_trades_sql("CHINTAMANI").unwrap();
    assert!(sql.contains("'CHINTAMANI'") && sql.contains("not t.void"));
    let sql = seed::set_tds_sql("AMS", 5).unwrap();
    assert!(sql.contains("tds_rate_bp = 5") && sql.contains("select tds_rate_bp"));
    assert!(seed::case_trade_parties_sql(&["RPLABCN1".into(), "RPLABCN2".into()])
        .unwrap()
        .contains("'RPLABCN1', 'RPLABCN2'"));
    assert!(seed::case_trade_parties_sql(&["x' or 1=1 --".into()]).is_err());
    assert!(seed::case_trade_parties_sql(&[]).is_err());
    assert_eq!(seed::int_rows("12|3\n\n4|0\r\n"), Ok(vec![vec![12, 3], vec![4, 0]]));
    assert!(seed::int_rows("1|x\n").is_err());
}

/// Dates for `seed_bars` and `alloc_run_after`: one day back keeps UTC,
/// and the allotment date is the message's UTC date.
#[test]
fn harness_given_dates() {
    assert_eq!(
        runner::shift_days("2026-11-24T05:44:00Z", -1).unwrap(),
        "2026-11-23T05:44:00.000Z"
    );
    assert_eq!(
        runner::shift_days("2026-03-01T00:30:00Z", -1).unwrap(),
        "2026-02-28T00:30:00.000Z"
    );
    assert_eq!(runner::utc_date("2026-11-25T05:45:00Z").unwrap(), "2026-11-25");
    assert_eq!(runner::utc_date("2026-11-25T23:59:59Z").unwrap(), "2026-11-25");
    assert!(runner::utc_date("25-11-2026").is_err());
    assert!(runner::shift_days("nope", -1).is_err());
}

/// `alloc_run_after` target: exactly one counterparty with at least one
/// package. A case that wrote no trade is an error, never a skipped run.
#[test]
fn harness_alloc_target_fails_closed() {
    assert_eq!(runner::alloc_target(&[vec![7, 3]]), Ok((7, 3)));
    let none = runner::alloc_target(&[]).unwrap_err();
    assert!(none.contains("no trade"), "{none}");
    assert!(runner::alloc_target(&[vec![7, 3], vec![8, 1]]).is_err());
    assert!(runner::alloc_target(&[vec![7]]).is_err());
    assert!(runner::alloc_target(&[vec![7, 0]]).is_err());
}

// ---- CR-192 (D-672): a message's t7 is only its own reply ----

/// The corpus group chat every case shares (`relevant()` matches it by digits).
const CR192_GROUP: &str = "120363000000000000@g.us";
/// t0 of `CUR` in the CR-192 cases.
const CR192_T0: &str = "2026-12-21T10:00:00.000Z";

fn cr192_t0() -> i64 {
    timing::parse_iso_utc_micros(CR192_T0).unwrap()
}

/// An ISO time `ms` milliseconds after (negative: before) `CR192_T0`.
fn cr192_at(ms: i64) -> String {
    let us = u64::try_from(cr192_t0() + ms * 1_000).unwrap();
    crate::booking_post::ops::rfc3339_utc(std::time::UNIX_EPOCH + Duration::from_micros(us))
}

/// A text send to the group, quoting `reply_to` when given.
fn cr192_text(seq: u64, reply_to: Option<&str>, at_ms: i64, body: &str) -> super::stub::SendRecord {
    let mut fields = json!({"phone": CR192_GROUP, "message": body});
    if let Some(r) = reply_to {
        fields["reply_message_id"] = json!(r);
    }
    super::stub::parse_record(&json!({
        "seq": seq, "kind": "text", "path": "/send/message", "fields": fields,
        "message_id": format!("3EB0{seq}"), "received_at": cr192_at(at_ms)
    }))
    .unwrap()
}

/// A reaction send to the group targeting `target`.
fn cr192_reaction(seq: u64, target: &str, emoji: &str, at_ms: i64) -> super::stub::SendRecord {
    super::stub::parse_record(&json!({
        "seq": seq, "kind": "reaction", "path": format!("/message/{target}/reaction"),
        "fields": {"message_id": target, "phone": CR192_GROUP, "emoji": emoji},
        "message_id": format!("3EB0{seq}"), "received_at": cr192_at(at_ms)
    }))
    .unwrap()
}

fn cr192_prev() -> Vec<String> {
    vec!["PREV".to_string()]
}

/// Requirement 5 / Acceptance 3, the race: after `CUR`'s `last_seq` read and
/// before its webhook post, a late send of `PREV` lands (5 ms before t0).
/// It must not become `CUR`'s t7; `CUR`'s own reply does, and t0 <= t7.
#[test]
fn harness_cr192_late_prev_send_is_not_next_t7() {
    let t0 = cr192_t0();
    let sends = vec![
        cr192_text(11, Some("PREV"), -5, "PREV late result"),
        cr192_reaction(12, "CUR", EYES, 40),
        cr192_text(13, Some("CUR"), 900, "CUR reply"),
    ];
    assert!(sends[0].received_at_micros < t0, "fixture: (a) lands before t0");
    let got = runner::first_reply(&sends, "CUR", &cr192_prev(), t0)
        .expect("CUR's own reply must be found");
    assert_eq!(
        got.seq, 13,
        "t7 must be CUR's reply (c), got seq {} at {} us vs t0 {} us (t7 - t0 = {} us)",
        got.seq,
        got.received_at_micros,
        t0,
        got.received_at_micros - t0
    );
    let rec = TimingRecord {
        t: [Some(t0), None, None, None, None, None, None, Some(got.received_at_micros)],
        ..TimingRecord::default()
    };
    assert!(rec.is_ordered(), "points out of order: t0 {t0} t7 {}", got.received_at_micros);
    assert!(!runner::attributable(&sends[0], "CUR", &cr192_prev(), t0));
    assert!(runner::attributable(&sends[1], "CUR", &cr192_prev(), t0));
    assert!(runner::attributable(&sends[2], "CUR", &cr192_prev(), t0));
}

/// Requirement 5, same race with no target id: the late send only matches
/// the chat digits and lands before t0, so it is not attributable.
#[test]
fn harness_cr192_late_untargeted_send_before_t0_dropped() {
    let t0 = cr192_t0();
    let sends = vec![
        cr192_text(21, None, -5, "late, quotes nothing"),
        cr192_reaction(22, "CUR", EYES, 40),
        cr192_text(23, Some("CUR"), 900, "CUR reply"),
    ];
    assert!(!runner::attributable(&sends[0], "CUR", &cr192_prev(), t0));
    let got = runner::first_reply(&sends, "CUR", &cr192_prev(), t0).expect("CUR reply");
    assert_eq!(got.seq, 23, "t7 picked seq {} (t7 - t0 = {} us)", got.seq, got.received_at_micros - t0);
    // One microsecond before t0 is still before t0.
    let mut edge = cr192_text(24, None, 0, "edge");
    edge.received_at_micros = t0 - 1;
    assert!(!runner::attributable(&edge, "CUR", &cr192_prev(), t0));
}

/// Requirement 5: a send that targets an earlier message is never `CUR`'s,
/// even when it arrives after t0 (text or reaction, any earlier id).
#[test]
fn harness_cr192_earlier_target_after_t0_dropped() {
    let t0 = cr192_t0();
    let earlier = vec!["P1".to_string(), "PREV".to_string()];
    for at in [0, 1, 900, 60_000] {
        assert!(!runner::attributable(&cr192_text(31, Some("PREV"), at, "x"), "CUR", &earlier, t0));
        assert!(!runner::attributable(&cr192_text(32, Some("P1"), at, "x"), "CUR", &earlier, t0));
        assert!(!runner::attributable(&cr192_reaction(33, "PREV", THUMBS_UP, at), "CUR", &earlier, t0));
    }
    let only_prev = vec![cr192_text(34, Some("PREV"), 900, "PREV result after t0")];
    assert!(
        runner::first_reply(&only_prev, "CUR", &earlier, t0).is_none(),
        "a PREV send after t0 must not be CUR's t7"
    );
}

/// Requirement 5: `CUR`'s own sends count, and a group send at or after t0
/// that quotes nothing counts too (a reply that does not quote the message).
#[test]
fn harness_cr192_own_and_untargeted_after_t0_attributable() {
    let t0 = cr192_t0();
    let prev = cr192_prev();
    assert!(runner::attributable(&cr192_text(41, Some("CUR"), 900, "r"), "CUR", &prev, t0));
    assert!(runner::attributable(&cr192_reaction(42, "CUR", THUMBS_UP, 900), "CUR", &prev, t0));
    assert!(runner::attributable(&cr192_text(43, None, 0, "at t0"), "CUR", &prev, t0));
    assert!(runner::attributable(&cr192_text(44, None, 700, "ask"), "CUR", &prev, t0));
    // A target that is neither earlier nor current falls back to the t0 rule.
    assert!(runner::attributable(&cr192_text(45, Some("OTHER"), 10, "x"), "CUR", &prev, t0));
    assert!(!runner::attributable(&cr192_text(46, Some("OTHER"), -10, "x"), "CUR", &prev, t0));
    // First message of a case: no earlier ids.
    assert!(runner::attributable(&cr192_text(47, Some("CUR"), 5, "r"), "CUR", &[], t0));

    let sends = vec![
        cr192_reaction(48, "CUR", EYES, 30),
        cr192_text(49, None, 700, "ask, quotes nothing"),
    ];
    let got = runner::first_reply(&sends, "CUR", &prev, t0).expect("unquoted reply is found");
    assert_eq!(got.seq, 49);
    // Only 👀 is skipped; a 👍 is a result.
    let thumbs = vec![cr192_reaction(50, "CUR", EYES, 30), cr192_reaction(51, "CUR", THUMBS_UP, 60)];
    assert_eq!(runner::first_reply(&thumbs, "CUR", &prev, t0).map(|s| s.seq), Some(51));
    let eyes_only = vec![cr192_reaction(52, "CUR", EYES, 30)];
    assert!(runner::first_reply(&eyes_only, "CUR", &prev, t0).is_none());
    assert!(runner::first_reply(&[], "CUR", &prev, t0).is_none());
}

/// `first_reply` keeps arrival order among attributable sends: the earliest
/// own reply wins, never a later one.
#[test]
fn harness_cr192_first_reply_arrival_order() {
    let t0 = cr192_t0();
    let sends = vec![
        cr192_text(61, Some("PREV"), -20, "prev"),
        cr192_text(62, Some("PREV"), 100, "prev after t0"),
        cr192_text(63, Some("CUR"), 400, "first"),
        cr192_text(64, Some("CUR"), 800, "second"),
    ];
    let got = runner::first_reply(&sends, "CUR", &cr192_prev(), t0).unwrap();
    assert_eq!(got.seq, 63);
}

/// Requirement 5, final-message wait (GC-04a-style `expect`: writes 2, 👀,
/// no reply_re): `PREV`'s 👀 and result send do not satisfy `CUR`.
#[test]
fn harness_cr192_prev_sends_do_not_satisfy_final_wait() {
    let t0 = cr192_t0();
    let prev = cr192_prev();
    let e = corpus::Expect {
        writes: 2,
        asks: 0,
        reply_re: None,
        eyes: true,
    };
    let all = vec![
        cr192_reaction(71, "PREV", EYES, 50),
        cr192_text(72, Some("PREV"), 300, "PREV result"),
    ];
    let attr: Vec<_> = all
        .iter()
        .filter(|s| runner::attributable(s, "CUR", &prev, t0))
        .cloned()
        .collect();
    let has_t7 = runner::first_reply(&all, "CUR", &prev, t0).is_some();
    assert!(!has_t7, "PREV's result is not CUR's t7");
    assert!(
        !runner::satisfied(Some(&e), &attr, has_t7),
        "PREV's 👀 + result must not end CUR's wait"
    );
    // Non-final message: PREV's result does not end CUR's wait either.
    assert!(!runner::satisfied(None, &attr, has_t7));

    // CUR's own 👀 and result do.
    let mut own = all.clone();
    own.push(cr192_reaction(73, "CUR", EYES, 60));
    own.push(cr192_text(74, Some("CUR"), 900, "CUR result"));
    let attr: Vec<_> = own
        .iter()
        .filter(|s| runner::attributable(s, "CUR", &prev, t0))
        .cloned()
        .collect();
    let t7 = runner::first_reply(&own, "CUR", &prev, t0).map(|s| s.seq);
    assert_eq!(t7, Some(74));
    assert!(runner::satisfied(Some(&e), &attr, t7.is_some()));
}

/// Acceptance 2, 5 and 7: `replay_message` filters with `attributable(` and
/// picks t7 with `first_reply(`; the old unconditional pick is gone; the
/// module doc cites CR-192 / D-672 and still CR-187 / D-667 and CR-170.
#[test]
fn harness_cr192_runner_source_uses_rule() {
    let src = include_str!("runner.rs");
    let body = src
        .split("fn replay_message(")
        .nth(1)
        .and_then(|s| s.split("\n    }\n").next())
        .expect("replay_message in runner.rs");
    assert!(body.contains("attributable("), "replay_message must filter with attributable");
    assert!(body.contains("first_reply("), "replay_message must pick t7 with first_reply");
    assert!(body.contains("satisfied("), "replay_message still waits through satisfied");
    assert!(body.contains("fake_advance_ms = advanced"), "fake_advance_ms still set at t7");
    assert!(
        !src.contains(".find(|s| !(s.kind == \"reaction\""),
        "the old unconditional t7 pick is still in runner.rs"
    );
    assert!(!src.contains("RED-RUN STUB"), "the CR-192 red-run stub is gone");
    let module_doc: String = src
        .lines()
        .take_while(|l| l.starts_with("//!") || l.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    for cite in ["CR-192", "D-672", "CR-187", "D-667", "CR-170"] {
        assert!(module_doc.contains(cite), "runner.rs module doc must cite {cite}");
    }
}

/// Feedback 1 (GC-03a in failed-1): a final message with `asks > 0` and no
/// `reply_re` is not done at its 👍; it is done once its attributable text
/// send (the ask) has arrived. `replay_message` ends a settled wait on
/// `satisfied(..) && ask_sent(..)`; other expects end where `satisfied` does.
#[test]
fn harness_cr192_final_ask_waits_for_text_send() {
    let t0 = cr192_t0();
    let prev = cr192_prev();
    let done = |e: Option<&corpus::Expect>, sends: &[super::stub::SendRecord], has: bool| {
        runner::satisfied(e, sends, has) && runner::ask_sent(e, sends)
    };
    let ask = corpus::Expect {
        writes: 1,
        asks: 1,
        reply_re: None,
        eyes: true,
    };
    let attr = |all: &[super::stub::SendRecord]| -> Vec<super::stub::SendRecord> {
        all.iter()
            .filter(|s| runner::attributable(s, "CUR", &prev, t0))
            .cloned()
            .collect()
    };
    let mut all = vec![
        cr192_reaction(81, "CUR", EYES, 40),
        cr192_reaction(82, "CUR", THUMBS_UP, 600),
    ];
    let has_t7 = runner::first_reply(&all, "CUR", &prev, t0).is_some();
    assert!(has_t7, "the 👍 is a result send");
    assert!(runner::satisfied(Some(&ask), &attr(&all), has_t7), "satisfied alone ends at the 👍");
    assert!(
        !done(Some(&ask), &attr(&all), has_t7),
        "asks 1, reply_re null: the wait must not end at the 👍"
    );
    // A PREV text send is not attributable, so it does not end the wait.
    all.push(cr192_text(83, Some("PREV"), 700, "PREV text"));
    assert!(!done(Some(&ask), &attr(&all), has_t7));
    // CUR's own ask (it quotes nothing) ends it.
    all.push(cr192_text(84, None, 900, "premium?"));
    assert!(done(Some(&ask), &attr(&all), has_t7));
    // A text send that quotes CUR ends it too.
    let quoted = vec![
        cr192_reaction(85, "CUR", EYES, 40),
        cr192_reaction(86, "CUR", THUMBS_UP, 600),
        cr192_text(87, Some("CUR"), 900, "premium?"),
    ];
    assert!(done(Some(&ask), &attr(&quoted), true));
    // Never looser than satisfied: no 👀, no end.
    assert!(!done(Some(&ask), &attr(&quoted[1..]), true));

    // asks 0, a reply_re, or a non-final message: ask_sent adds nothing.
    let thumbs = attr(&quoted[..2]);
    let no_ask = corpus::Expect { asks: 0, ..ask.clone() };
    assert!(runner::ask_sent(Some(&no_ask), &thumbs));
    assert!(done(Some(&no_ask), &thumbs, true));
    let with_re = corpus::Expect {
        reply_re: Some(regex::Regex::new("Premium").unwrap()),
        ..ask.clone()
    };
    assert!(runner::ask_sent(Some(&with_re), &thumbs));
    assert!(runner::ask_sent(None, &thumbs));
    assert!(runner::ask_sent(None, &[]));

    // replay_message applies it on top of satisfied, in the settled branch.
    let src = include_str!("runner.rs");
    let body = src
        .split("fn replay_message(")
        .nth(1)
        .and_then(|s| s.split("\n    }\n").next())
        .expect("replay_message in runner.rs");
    assert!(
        body.contains("satisfied(expect, &sends, timing.t[7].is_some()) && ask_sent(expect, &sends)"),
        "replay_message must end a settled wait on satisfied && ask_sent"
    );
}
