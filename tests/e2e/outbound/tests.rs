//! U3.25 acceptance tests (annex `07a-test-plan-annex.md`): AT-FR-73-a,
//! AT-FR-75-b, AT-FR-132-a, AT-FR-133-a, AT-FR-135-a, AT-FR-135-b. Where
//! the annex row says "client and supplier", each side is its own test.
//!
//! Sends are counted on the fake WA bridge only, filtered to the numbers
//! each test generated, so other suites' sends never count. Every test
//! holds the cross-process stack lock and sets the gate state it needs.
//! A "0 sends" claim is checked only after the row is seen held (so the
//! handoff has run) and then over a settle window.
//!
//! The acceptance tests need the compose stack and are `#[ignore]`d under a
//! plain `cargo test`. Run them with the stack up:
//! `docker compose -f compose.test.yml up -d --wait` then
//! `cargo test -p toolaah-e2e outbound:: -- --ignored`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]

use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::thread;
use std::time::Duration;

use super::StackLock;
use super::api::{
    self, Clock, Core, E2eError, Gate, Held, R, Role, Send, Stub, digits, fail, fresh_number,
};
use super::json;
use crate::stack::{RetryPolicy, SERVICES, wait_healthy};

const POLL: Duration = Duration::from_millis(100);
/// Up to 20 s for something that must happen (a send, a held row, expiry).
const WAIT_POLLS: u32 = 200;
/// 4 s during which something must not happen.
const SETTLE_POLLS: u32 = 40;
const TIMEOUT: Duration = Duration::from_secs(5);

/// FR-75 group ask text (02-prd-channels.md FR-75).
const ASK_TEXT: &str = "Give me a contact number for this booking to save";

struct Ctx {
    _lock: StackLock,
    core: Core,
    stub: Stub,
    clock: Clock,
}

fn addr(name: &str) -> R<SocketAddr> {
    SERVICES
        .iter()
        .find(|s| s.name == name)
        .and_then(|s| s.host_addr)
        .ok_or_else(|| E2eError(format!("{name} has no published address")))
}

fn setup() -> R<Ctx> {
    let lock = StackLock::acquire(Duration::from_secs(900), Duration::from_millis(200))
        .map_err(|e| E2eError(format!("stack lock: {e}")))?;
    let policy = RetryPolicy {
        attempts: NonZeroU32::new(10).ok_or_else(|| E2eError("attempts".into()))?,
        timeout: Duration::from_secs(1),
        pause: Duration::from_millis(500),
    };
    for svc in &SERVICES {
        if let (Some(a), Some(path)) = (svc.host_addr, svc.health_path) {
            wait_healthy(a, path, &policy)
                .map_err(|e| E2eError(format!("{} not healthy: {e}", svc.name)))?;
        }
    }
    let core_addr = addr("toolaah-core")?;
    Ok(Ctx {
        _lock: lock,
        core: Core {
            addr: core_addr,
            timeout: TIMEOUT,
        },
        stub: Stub {
            addr: addr("toolaah-gowa-stub")?,
            timeout: TIMEOUT,
        },
        clock: Clock {
            core: core_addr,
            bridge: addr("toolaah-wa-bridge")?,
            timeout: TIMEOUT,
        },
    })
}

/// Polls `f` until it yields `Some`, up to `WAIT_POLLS`.
fn wait_for<T>(what: &str, mut f: impl FnMut() -> R<Option<T>>) -> R<T> {
    let mut last_err = None;
    for _ in 0..WAIT_POLLS {
        match f() {
            Ok(Some(v)) => return Ok(v),
            Ok(None) => {}
            Err(e) => last_err = Some(e),
        }
        thread::sleep(POLL);
    }
    fail(format!(
        "timed out waiting for {what}{}",
        last_err.map(|e| format!(" (last error: {e})")).unwrap_or_default()
    ))
}

/// Checks `f` on every poll of the settle window; the first `Err` fails.
fn hold_steady(mut f: impl FnMut() -> R<()>) -> R<()> {
    for _ in 0..SETTLE_POLLS {
        f()?;
        thread::sleep(POLL);
    }
    f()
}

fn no_sends(stub: &Stub, numbers: &[String], why: &str) -> R<()> {
    let sends = stub.sends_to(numbers)?;
    if sends.is_empty() {
        Ok(())
    } else {
        fail(format!(
            "{why}: expected 0 sends to {numbers:?}, fake WA bridge recorded {}: {sends:?}",
            sends.len()
        ))
    }
}

/// Held rows of `party` once at least one is `HELD_GATED`.
fn wait_held(core: &Core, party: i64) -> R<Vec<Held>> {
    wait_for(&format!("a HELD_GATED outbox row for party {party}"), || {
        let rows = core.held_for(party)?;
        Ok((!rows.is_empty() && rows.iter().all(|h| h.state == "HELD_GATED")).then_some(rows))
    })
}

/// `ids` are all still listed as `state`.
fn still(core: &Core, party: i64, ids: &[i64], state: &str) -> R<()> {
    let rows = core.held_for(party)?;
    for id in ids {
        match rows.iter().find(|h| h.id == *id) {
            Some(h) if h.state == state => {}
            Some(h) => return fail(format!("outbox row {id} is {}, expected {state}", h.state)),
            None => {
                return fail(format!(
                    "outbox row {id} left the held list, expected {state}"
                ));
            }
        }
    }
    Ok(())
}

/// A new party with the switch ON (FR-132, manual flip in Settings) and
/// `n` fresh saved numbers (FR-74).
fn party_on_with_numbers(core: &Core, role: Role, n: usize) -> R<(i64, Vec<String>)> {
    let party = core.create_party(role)?;
    let numbers = add_numbers(core, party, n)?;
    core.set_switch(party, true, 1)?;
    Ok((party, numbers))
}

fn add_numbers(core: &Core, party: i64, n: usize) -> R<Vec<String>> {
    let mut numbers = Vec::new();
    for i in 0..n {
        let number = fresh_number();
        core.add_contact(
            party,
            &number,
            &format!("HO{:016X}{i}", api::random_u64()),
        )?;
        numbers.push(number);
    }
    Ok(numbers)
}

/// The FR-130 body for the serial 111 terms `Core::complete_trade` books
/// (`04-lld/07-delta-v038-confirm.md` §2.1; golden 21:08).
fn check_fr130_body(text: &str) -> R<()> {
    let lines: Vec<&str> = text.lines().collect();
    let has = |l: &str| lines.contains(&l);
    let starts = |p: &str| lines.iter().any(|l| l.starts_with(p));
    let mut missing = Vec::new();
    if lines.first() != Some(&"Order Confirmed:") {
        missing.push("first line `Order Confirmed:`".to_string());
    }
    for l in [
        "*Religo Ventures LLP*",
        "Product Name:  SILVER",
        "Premium:  *-₹300 / 1 KG*",
        "Product Quantity:  *955 Kg/ 32 Peti*",
        "Buy/Sell Type:  Buy",
        "Thank You & Regards,",
        "Religo Ventures LLP",
    ] {
        if !has(l) {
            missing.push(format!("line `{l}`"));
        }
    }
    for p in ["Client Name:  ", "Reference Rate (MCX):  *₹1,53,752 / 1 KG*"] {
        if !starts(p) {
            missing.push(format!("line starting `{p}`"));
        }
    }
    let time_ok = lines.iter().any(|l| {
        l.strip_prefix("Time:").is_some_and(|t| {
            let b = t.as_bytes();
            b.len() == 20
                && [0, 1, 3, 4, 6, 7, 9, 10, 12, 13, 15, 16]
                    .iter()
                    .all(|&i| b[i].is_ascii_digit())
                && b[2] == b'-'
                && b[5] == b'-'
                && b[8] == b'_'
                && b[11] == b':'
                && b[14] == b':'
                && (t.ends_with(" AM") || t.ends_with(" PM"))
        })
    });
    if !time_ok {
        missing.push("line `Time:DD-MM-YY_hh:mm:ss AM|PM` (no space after colon)".into());
    }
    if !lines
        .iter()
        .any(|l| l.starts_with("*RTGS PAYABLE AFTER TDS(0.1%) = ") && l.ends_with("₹15,07,96,513*"))
    {
        missing.push("payable line ending `₹15,07,96,513*` (TDS 0.1%)".into());
    }
    for banned in ["Rate Applied", "Transaction No"] {
        if text.contains(banned) {
            missing.push(format!("no `{banned}` (present)"));
        }
    }
    if missing.is_empty() {
        Ok(())
    } else {
        fail(format!(
            "FR-130 body mismatch: {}\n--- body ---\n{text}",
            missing.join("; ")
        ))
    }
}

// ---------------------------------------------------------------------
// AT-FR-73-a: trade complete, party ON, global OPEN, 2 distinct nos:
// 2 FR-130 sends (fake WA bridge).
// ---------------------------------------------------------------------
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn at_fr_73_a() -> R<()> {
    let cx = setup()?;
    cx.core.ensure_gate(Gate::Open)?;
    let (party, numbers) = party_on_with_numbers(&cx.core, Role::Client, 2)?;
    if digits(&numbers[0]) == digits(&numbers[1]) {
        return fail("generated numbers collided; rerun");
    }

    cx.core.complete_trade(party)?;

    wait_for("2 confirmation sends", || {
        Ok((cx.stub.sends_to(&numbers)?.len() >= 2).then_some(()))
    })?;
    hold_steady(|| {
        let n = cx.stub.sends_to(&numbers)?.len();
        if n == 2 {
            Ok(())
        } else {
            fail(format!("expected exactly 2 sends, got {n}"))
        }
    })?;

    let sends: Vec<Send> = cx.stub.sends_to(&numbers)?;
    for number in &numbers {
        let to_this = sends
            .iter()
            .filter(|s| digits(&s.phone) == digits(number))
            .count();
        if to_this != 1 {
            return fail(format!("expected 1 send to {number}, got {to_this}: {sends:?}"));
        }
    }
    for s in &sends {
        if s.kind != "text" {
            return fail(format!("confirmation must be a text send: {s:?}"));
        }
        check_fr130_body(s.message.as_deref().unwrap_or(""))?;
    }
    if sends[0].message != sends[1].message {
        return fail("both numbers must get the same FR-130 text");
    }
    cx.core.ensure_gate(Gate::Closed)
}

// ---------------------------------------------------------------------
// AT-FR-75-b: no-number ask still in group; after reply saved, global
// CLOSED: 0 sends, held (FR-135); same-day open: held stay held, only new
// sends (client and supplier).
// ---------------------------------------------------------------------
fn at_fr_75_b(role: Role) -> R<()> {
    let cx = setup()?;
    cx.core.ensure_gate(Gate::Closed)?;
    let party = cx.core.create_party(role)?;
    cx.core.set_switch(party, true, 1)?;
    let asks_before: Vec<i64> = cx
        .stub
        .sends()?
        .into_iter()
        .filter(|s| s.message.as_deref().is_some_and(|m| m.contains(ASK_TEXT)))
        .map(|s| s.seq)
        .collect();

    cx.core.complete_trade(party)?;

    // The ask goes to the group although the gate is CLOSED (group posts
    // are not gated, FR-133).
    let ask = wait_for("the FR-75 group ask", || {
        Ok(cx.stub.sends()?.into_iter().find(|s| {
            !asks_before.contains(&s.seq)
                && s.message.as_deref().is_some_and(|m| m.contains(ASK_TEXT))
        }))
    })?;
    let allow = cx.core.lks_allowlist()?;
    if !allow.contains(&digits(&ask.phone)) {
        return fail(format!(
            "FR-75 ask went to {}, which is not an LKS group JID {allow:?}",
            ask.phone
        ));
    }
    hold_steady(|| {
        let n = cx
            .stub
            .sends()?
            .iter()
            .filter(|s| {
                !asks_before.contains(&s.seq)
                    && s.message.as_deref().is_some_and(|m| m.contains(ASK_TEXT))
            })
            .count();
        if n == 1 {
            Ok(())
        } else {
            fail(format!("expected exactly 1 FR-75 ask for one booking, got {n}"))
        }
    })?;

    // A group member replies to the ask with the number.
    let number = fresh_number();
    let numbers = vec![number.clone()];
    let group_jid = if ask.phone.contains('@') {
        ask.phone.clone()
    } else {
        format!("{}@g.us", ask.phone)
    };
    let reply_id = format!("3EB0{:016X}", api::random_u64());
    cx.stub.inbound(
        &reply_id,
        &group_jid,
        "919811100001@s.whatsapp.net",
        &number,
        Some(&ask.message_id),
    )?;
    let saved = wait_for("the reply number saved as a contact (FR-74/75)", || {
        Ok(cx
            .core
            .contacts(party)?
            .into_iter()
            .find(|c| digits(&c.number) == digits(&number)))
    })?;
    if saved.source_msg_id.as_deref().is_none_or(str::is_empty) {
        return fail(format!("saved contact has no source msg id (FR-74): {saved:?}"));
    }

    // Global CLOSED: held, 0 sends.
    let held = wait_held(&cx.core, party)?;
    let held_ids: Vec<i64> = held.iter().map(|h| h.id).collect();
    hold_steady(|| no_sends(&cx.stub, &numbers, "gate CLOSED after reply saved"))?;

    // Same trading day, gate opens: held rows stay held, nothing goes.
    cx.core.ensure_gate(Gate::Open)?;
    hold_steady(|| {
        still(&cx.core, party, &held_ids, "HELD_GATED")?;
        no_sends(&cx.stub, &numbers, "gate opened: held rows must not auto-send")
    })?;

    // Only new sends go.
    cx.core.complete_trade(party)?;
    wait_for("the new confirmation send", || {
        Ok((!cx.stub.sends_to(&numbers)?.is_empty()).then_some(()))
    })?;
    hold_steady(|| {
        let n = cx.stub.sends_to(&numbers)?.len();
        if n != 1 {
            return fail(format!(
                "expected exactly 1 send (the new trade only), got {n}"
            ));
        }
        still(&cx.core, party, &held_ids, "HELD_GATED")
    })?;
    cx.core.ensure_gate(Gate::Closed)
}

#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn at_fr_75_b_client() -> R<()> {
    at_fr_75_b(Role::Client)
}

#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn at_fr_75_b_supplier() -> R<()> {
    at_fr_75_b(Role::Supplier)
}

// ---------------------------------------------------------------------
// AT-FR-132-a: new client, switch default OFF: complete trade, 0 sends.
// The global gate is OPEN so the switch alone must stop it.
// ---------------------------------------------------------------------
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn at_fr_132_a() -> R<()> {
    let cx = setup()?;
    cx.core.ensure_gate(Gate::Open)?;
    let party = cx.core.create_party(Role::Client)?;
    let numbers = add_numbers(&cx.core, party, 2)?;

    cx.core.complete_trade(party)?;

    wait_held(&cx.core, party)?;
    let r = hold_steady(|| no_sends(&cx.stub, &numbers, "party switch default OFF"));
    cx.core.ensure_gate(Gate::Closed)?;
    r
}

// ---------------------------------------------------------------------
// AT-FR-133-a: global CLOSED (default), client ON: 0 confirmation sends,
// held (FR-135).
// ---------------------------------------------------------------------
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn at_fr_133_a() -> R<()> {
    let cx = setup()?;
    cx.core.ensure_gate(Gate::Closed)?;
    let (party, numbers) = party_on_with_numbers(&cx.core, Role::Client, 2)?;

    cx.core.complete_trade(party)?;

    let held = wait_held(&cx.core, party)?;
    let ids: Vec<i64> = held.iter().map(|h| h.id).collect();
    hold_steady(|| {
        still(&cx.core, party, &ids, "HELD_GATED")?;
        no_sends(&cx.stub, &numbers, "global gate CLOSED")
    })
}

// ---------------------------------------------------------------------
// AT-FR-135-a / -b: held Mon; Settings default 00:00 IST.
//  a: Mon 23:59:59 IST: still held, not expired, 0 sends, no expiry log.
//  b: Tue 00:00:00 IST: expired, FR-2 log, 0 sends, never auto-sent.
// ---------------------------------------------------------------------
/// 10:00:00 -> 23:59:59 IST.
const TO_DAY_END_MINUS_1S_MS: u64 = (13 * 3600 + 59 * 60 + 59) * 1000;

fn held_monday(cx: &Ctx, role: Role, monday: (u32, u32, u32)) -> R<(i64, Vec<String>, Vec<i64>)> {
    cx.core.ensure_gate(Gate::Closed)?;
    cx.core.ensure_trading_day_end("00:00")?;
    let (y, m, d) = monday;
    cx.clock.set(&api::ist_to_utc(y, m, d, 10, 0, 0))?;
    let (party, numbers) = party_on_with_numbers(&cx.core, role, 1)?;
    cx.core.complete_trade(party)?;
    let held = wait_held(&cx.core, party)?;
    let ids = held.iter().map(|h| h.id).collect();
    Ok((party, numbers, ids))
}

fn no_expiry_log(core: &Core, ids: &[i64]) -> R<()> {
    for id in ids {
        let evs = core.outbox_events(*id)?;
        if let Some(e) = evs.iter().find(|e| api::is_expiry_event(e)) {
            return fail(format!("outbox row {id} has an expiry event too early: {e}"));
        }
    }
    Ok(())
}

fn at_fr_135_a(role: Role, monday: (u32, u32, u32)) -> R<()> {
    let cx = setup()?;
    let (party, numbers, ids) = held_monday(&cx, role, monday)?;

    cx.clock.advance_ms(TO_DAY_END_MINUS_1S_MS)?;

    hold_steady(|| {
        still(&cx.core, party, &ids, "HELD_GATED")?;
        no_expiry_log(&cx.core, &ids)?;
        no_sends(&cx.stub, &numbers, "Mon 23:59:59 IST, still held")
    })
}

fn at_fr_135_b(role: Role, monday: (u32, u32, u32)) -> R<()> {
    let cx = setup()?;
    let (party, numbers, ids) = held_monday(&cx, role, monday)?;

    cx.clock.advance_ms(TO_DAY_END_MINUS_1S_MS)?;
    cx.clock.advance_ms(1_000)?; // Tue 00:00:00 IST

    wait_for("held rows to be HELD_EXPIRED at Tue 00:00:00 IST", || {
        Ok(still(&cx.core, party, &ids, "HELD_EXPIRED").is_ok().then_some(()))
    })?;
    for id in &ids {
        let evs = cx.core.outbox_events(*id)?;
        let n = evs.iter().filter(|e| api::is_expiry_event(e)).count();
        if n != 1 {
            return fail(format!(
                "outbox row {id}: expected one FR-2 expiry event, got {n}: {evs:?}"
            ));
        }
    }
    no_sends(&cx.stub, &numbers, "expired at day end")?;

    // Never auto-sent later: opening the gate (switch already ON) and
    // moving on in time sends nothing for the expired rows.
    cx.core.ensure_gate(Gate::Open)?;
    cx.clock.advance_ms(3_600_000)?;
    let r = hold_steady(|| {
        still(&cx.core, party, &ids, "HELD_EXPIRED")?;
        no_sends(&cx.stub, &numbers, "expired row after gate open")
    });
    cx.core.ensure_gate(Gate::Closed)?;
    r
}

#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn at_fr_135_a_client() -> R<()> {
    at_fr_135_a(Role::Client, (2026, 11, 30))
}

#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn at_fr_135_a_supplier() -> R<()> {
    at_fr_135_a(Role::Supplier, (2026, 12, 7))
}

#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn at_fr_135_b_client() -> R<()> {
    at_fr_135_b(Role::Client, (2026, 12, 14))
}

#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn at_fr_135_b_supplier() -> R<()> {
    at_fr_135_b(Role::Supplier, (2026, 12, 21))
}

// ---------------------------------------------------------------------
// Harness self-tests (no stack).
// ---------------------------------------------------------------------
#[test]
fn outbound_harness_digits_and_ist() {
    assert_eq!(digits("+91 98000-00001"), "919800000001");
    assert_eq!(digits("919800000001@s.whatsapp.net"), "919800000001");
    assert_eq!(digits("919800000001:12@s.whatsapp.net"), "919800000001");
    // Mon 30-11-2026 10:00 IST = 04:30Z; 00:00 IST = previous day 18:30Z.
    assert_eq!(api::ist_to_utc(2026, 11, 30, 10, 0, 0), "2026-11-30T04:30:00Z");
    assert_eq!(api::ist_to_utc(2026, 12, 1, 0, 0, 0), "2026-11-30T18:30:00Z");
    assert_eq!(api::ist_to_utc(2027, 1, 1, 5, 29, 59), "2026-12-31T23:59:59Z");
    assert_eq!(api::ist_to_utc(2028, 3, 1, 0, 0, 0), "2028-02-29T18:30:00Z");
    let n = fresh_number();
    assert!(n.starts_with("+919") && n.len() == 13, "{n}");
}

#[test]
fn outbound_harness_parses_lists() {
    let held = api::parse_held(&json!({"items": [
        {"id": 5, "state": "HELD_GATED", "party_id": 9},
        {"id": "6", "state": "HELD_EXPIRED", "party_id": "9"}
    ], "next_cursor": null}))
    .unwrap();
    assert_eq!(held.len(), 2);
    assert_eq!(held[1].id, 6);
    assert_eq!(held[1].party_id, Some(9));
    assert!(api::parse_held(&json!([{"state": "HELD_GATED"}])).is_err());

    let sends = api::parse_sends(&json!([
        {"seq": 1, "kind": "text", "path": "/send/message",
         "fields": {"phone": "919800000001", "message": "hi"}, "message_id": "3EB0A"},
        {"seq": 2, "kind": "file", "path": "/send/file",
         "fields": {"phone": "911", "caption": "c", "file_name": "a.pdf"}, "message_id": "3EB0B"}
    ]))
    .unwrap();
    assert_eq!(sends[0].message.as_deref(), Some("hi"));
    assert_eq!(sends[1].message.as_deref(), Some("c"));
    assert!(api::is_expiry_event(&json!({"action": "outbox.held_expired"})));
    assert!(!api::is_expiry_event(&json!({"action": "outbox.held"})));
}

#[test]
fn outbound_harness_json() {
    let v = json::parse(br#" {"b": [1, -2, 18446744073709551615, 1.5e2, true, null],
        "a": "q\"\\\/\n\u00e9\ud83d\ude00\u0001", "c": {}} "#)
    .unwrap();
    assert_eq!(v.get("b").and_then(|b| b.as_array()).map(Vec::len), Some(6));
    assert_eq!(v["b"][1].as_i64(), Some(-2));
    assert_eq!(v["b"][2].as_u64(), Some(u64::MAX));
    assert_eq!(v["b"][0].as_u64(), Some(1));
    assert_eq!(v["b"][1].as_u64(), None);
    assert_eq!(v["a"].as_str(), Some("q\"\\/\né😀\u{1}"));
    assert!(v["missing"].is_null());
    assert_eq!(
        v.to_string(),
        r#"{"a":"q\"\\/\né😀\u0001","b":[1,-2,18446744073709551615,150.0,true,null],"c":{}}"#
    );
    assert_eq!(json::parse(v.to_string().as_bytes()).unwrap(), v);
    for bad in [
        &b""[..],
        b"{",
        b"[1,]",
        b"{\"a\":1,}",
        b"01",
        b"1.",
        b"\"\\x\"",
        b"\"\\ud83d\"",
        b"\"a\nb\"",
        b"nul",
        b"{} x",
        b"{'a':1}",
    ] {
        assert!(json::parse(bad).is_err(), "{}", String::from_utf8_lossy(bad));
    }
    let deep = "[".repeat(200) + &"]".repeat(200);
    assert!(json::parse(deep.as_bytes()).is_err());

    let tag = "X1";
    let r: Option<&str> = Some("3EB0");
    let mut body = json!({
        "code": format!("HO{tag}"),
        "n": 10,
        "neg": -1,
        "on": false,
        "roles": ["client", tag],
        "qty": { "value": "9550000", "unit_code": "kg" },
        "none": null,
    });
    if let (Some(r), Some(o)) = (r, body.as_object_mut()) {
        o.insert("replied_to_id".into(), json!(r));
    }
    assert_eq!(
        json!({ "payload": body, "empty": {}, "list": [] }).to_string(),
        r#"{"empty":{},"list":[],"payload":{"code":"HOX1","n":10,"neg":-1,"none":null,"on":false,"qty":{"unit_code":"kg","value":"9550000"},"replied_to_id":"3EB0","roles":["client","X1"]}}"#
    );
}

#[test]
fn outbound_harness_fr130_body_check() {
    let golden = "Order Confirmed:\n\n*Religo Ventures LLP*\n\nClient Name:  SUSHWANI JEWELLERS\n\
Product Name:  SILVER\nReference Rate (MCX):  *₹1,53,752 / 1 KG* (excl. GST)\n\
Premium:  *-₹300 / 1 KG*\nProduct Quantity:  *955 Kg/ 32 Peti*\nBuy/Sell Type:  Buy\n\n\
Time:27-11-26_01:08:05 PM\n\n*RTGS PAYABLE AFTER TDS(0.1%) = APPROXIMATELY ₹15,07,96,513*\n\n\
Thank You & Regards,\nReligo Ventures LLP\n";
    check_fr130_body(golden).unwrap();
    assert!(check_fr130_body(&golden.replace("Time:27", "Time: 27")).is_err());
    assert!(check_fr130_body(&golden.replace("Name:  SILVER", "Name: SILVER")).is_err());
    assert!(check_fr130_body(&format!("{golden}Transaction No:  111\n")).is_err());
    assert!(check_fr130_body(&golden.replace("15,07,96,513", "15,07,96,514")).is_err());
}
