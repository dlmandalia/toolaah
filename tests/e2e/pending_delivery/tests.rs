//! U3.31 e2e: R7 and R8 (HTTP params, 400 2026), R15 (WA grammar), R9-R11b
//! (WA actor, 2027), the PRD v0.55 fixture end to end, and 3007 on HTTP and
//! WA (04-lld/10-delta-v053-api.md §1-§3; data.md §2-§5, §7).
//!
//! WA replies are read from the fake bridge's send log, filtered to the chat
//! each test generated. Quantities are the schema's 1e-4 unit, so 1 kg is
//! [`KG`]; HTTP qty fields are those integers as JSON strings and WA lines
//! use 4 decimals (U2.55 render).
//!
//! The tests need the compose stack and are `#[ignore]`d under a plain
//! `cargo test`. Run them with the stack up:
//! `docker compose -f compose.test.yml up -d --wait` then
//! `cargo test -p toolaah-e2e pending_delivery:: -- --ignored`.

use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::thread;
use std::time::Duration;

use crate::booking_post::api::obj;
use crate::booking_post::db;
use crate::outbound::StackLock;
use crate::outbound::api::{
    self, Core, E2eError, R, Role, SILVER_ID, Stub, digits, fail, fresh_number, random_u64,
};
use crate::outbound::http::{self, Response};
use crate::outbound::json::Value;
use crate::stack::{RetryPolicy, SERVICES, wait_healthy};

const PATH: &str = "/v1/reports/pending-delivery";
const TIMEOUT: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(100);
/// Up to 20 s for a WA reply.
const WAIT_POLLS: u32 = 200;
/// After the first reply message, time for the rest of a multi-message reply.
const SETTLE: Duration = Duration::from_secs(1);
/// 1 kg in the schema's 1e-4 unit.
const KG: i64 = 10_000;

/// api.md §1: each of these in the query, a header or the body is 400 2026.
const DATE_PARAMS: [&str; 6] = ["date", "from", "to", "promised_date", "range", "as_of"];
/// api.md §2: the only WA texts that run the report.
const TOKENS: [&str; 4] = [
    "pending delivery",
    "pending-delivery",
    "pendingdelivery",
    "pending",
];
/// First line of the U2.55 help text.
const HELP_HEAD: &str = "To get the pending-delivery report";
/// First line of a U2.55 report.
const REPORT_HEAD: &str = "Pending delivery";
const GRAND_HEAD: &str = "Grand totals";

/// The CR-034 settle stamp statement (`crates/toolaah-delivery/src/extra_short/closed_short_stamp.rs`) with literals.
fn stamp_sql(trade: i64, short: i64) -> String {
    format!(
        "UPDATE trade SET closed_short_at = clock_timestamp(), short_closed_qty = {short}, \
         version = version + 1 WHERE id = {trade} AND closed_short_at IS NULL"
    )
}

struct Ctx {
    _lock: StackLock,
    core: Core,
    stub: Stub,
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
    Ok(Ctx {
        _lock: lock,
        core: Core {
            addr: addr("toolaah-core")?,
            timeout: TIMEOUT,
        },
        stub: Stub {
            addr: addr("toolaah-gowa-stub")?,
            timeout: TIMEOUT,
        },
    })
}

// ---------------------------------------------------------------- HTTP

/// `GET /v1/reports/pending-delivery[?query]` as the UI, with extra headers
/// and an optional JSON body (sent with its own `Content-Length`).
fn report(core: &Core, query: &str, extra: &[(&str, String)], body: Option<&Value>) -> R<Response> {
    let path = if query.is_empty() {
        PATH.to_string()
    } else {
        format!("{PATH}?{query}")
    };
    let mut headers = vec![
        ("X-Source", "ui".to_string()),
        ("X-Actor", api::ACTOR.to_string()),
    ];
    headers.extend(extra.iter().cloned());
    if let Some(b) = body {
        headers.push(("Content-Type", "application/json".to_string()));
        headers.push(("Content-Length", b.to_string().len().to_string()));
    }
    http::request(core.addr, "GET", &path, &headers, body, TIMEOUT)
        .map_err(|e| E2eError(format!("GET {path}: {e}")))
}

/// A problem+json reply with `status`, `code_num` and `code`, and no report fields.
fn expect_problem(resp: &Response, status: u16, code_num: i64, code: &str, what: &str) -> R<()> {
    if resp.status != status {
        return fail(format!(
            "{what}: GET {PATH} -> {} (want {status} {code_num}): {}",
            resp.status,
            resp.text().chars().take(300).collect::<String>()
        ));
    }
    let ct = resp.header("content-type").unwrap_or_default();
    if !ct.starts_with("application/problem+json") {
        return fail(format!("{what}: content-type {ct:?}, want problem+json"));
    }
    let v = resp
        .json()
        .map_err(|e| E2eError(format!("{what}: problem body not JSON: {e}")))?;
    if v.get("code_num").and_then(Value::as_i64) != Some(code_num)
        || v.get("code").and_then(Value::as_str) != Some(code)
    {
        return fail(format!("{what}: want {code_num} {code}, got {v}"));
    }
    if v.get("sections").is_some() || v.get("grand").is_some() {
        return fail(format!("{what}: error body carries report data: {v}"));
    }
    Ok(())
}

/// A qty field (JSON string of the 1e-4 integer).
fn qty(v: &Value, key: &str) -> R<i64> {
    v.get(key)
        .and_then(Value::as_str)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| E2eError(format!("no qty {key} in {v}")))
}

fn array<'a>(v: &'a Value, key: &str) -> R<&'a Vec<Value>> {
    v.get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| E2eError(format!("no array {key} in report body")))
}

/// The 200 staff report.
fn staff_report(core: &Core) -> R<Value> {
    let resp = report(core, "", &[], None)?;
    if resp.status != 200 {
        return fail(format!(
            "GET {PATH} -> {}: {}",
            resp.status,
            resp.text().chars().take(300).collect::<String>()
        ));
    }
    resp.json()
        .map_err(|e| E2eError(format!("report body not JSON: {e}")))
}

/// The `(party, side)` section of a report body.
fn section<'a>(body: &'a Value, party: i64, side: &str) -> R<&'a Value> {
    array(body, "sections")?
        .iter()
        .find(|s| {
            s.get("party_id").and_then(Value::as_i64) == Some(party)
                && s.get("side").and_then(Value::as_str) == Some(side)
        })
        .ok_or_else(|| E2eError(format!("no {side} section for party {party}")))
}

// ---------------------------------------------------------------- seed rows

fn scalar(sql: &str) -> R<i64> {
    let rows = db::query(sql)?;
    rows.first()
        .and_then(|r| r.first())
        .and_then(|c| c.as_deref())
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| E2eError(format!("no integer from `{sql}`: {rows:?}")))
}

fn text_of(sql: &str) -> R<String> {
    let rows = db::query(sql)?;
    rows.first()
        .and_then(|r| r.first())
        .and_then(|c| c.clone())
        .ok_or_else(|| E2eError(format!("no text from `{sql}`: {rows:?}")))
}

/// A regular, unvoided silver trade; `promised` is `YYYY-MM-DD` or None ('No date').
fn trade(party: i64, side: &str, qty: i64, promised: Option<&str>) -> R<i64> {
    let serial = 1_000_000_000 + random_u64() % 1_000_000_000;
    let date = promised.map_or("NULL".to_string(), |d| format!("date '{d}'"));
    scalar(&format!(
        "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
         tax_profile, promised_date, price_state, serial, ref, source, trade_day) \
         VALUES ('{side}', 'regular', 'FIXED_MCX', {party}, {SILVER_ID}, {qty}, '{{}}'::jsonb, \
         {date}, 'OPEN_UNPRICED', {serial}, 'U331-{:016x}', 'ui', current_date) RETURNING id",
        random_u64()
    ))
}

/// One bar of `weight` on a new receipt, allocated RELEASED to `trade`.
fn deliver(trade: i64, weight: i64) -> R<()> {
    let seq = random_u64() % 2_000_000_000;
    db::query(&format!(
        "WITH r AS (INSERT INTO receipt (trade_id, received_at) VALUES ({trade}, now()) RETURNING id), \
         b AS (INSERT INTO bar (commodity_id, lot, seq, weight, receipt_id, brand, supplier_party_id) \
           SELECT t.commodity_id, 'U331E2E', {seq}, {weight}, r.id, 'U331', t.counterparty_id \
           FROM trade t, r WHERE t.id = {trade} RETURNING id) \
         INSERT INTO allocation (bar_id, trade_id, state, delivery_date) \
         SELECT b.id, {trade}, 'RELEASED', current_date FROM b"
    ))
    .map(|_| ())
}

fn party_name(id: i64) -> R<String> {
    text_of(&format!("SELECT display_name FROM party WHERE id = {id}"))
}

/// A new group chat registered as dest class `lks_group`.
fn lks_group() -> R<String> {
    let jid = format!("120363{:012}@g.us", random_u64() % 1_000_000_000_000);
    db::query(&format!(
        "INSERT INTO dest_jid (jid, class, allowlist_version) VALUES ('{jid}', 'lks_group', 1)"
    ))?;
    Ok(jid)
}

/// A new group chat with no `dest_jid` row.
fn plain_group() -> String {
    format!("120363{:012}@g.us", random_u64() % 1_000_000_000_000)
}

fn dm(number: &str) -> String {
    format!("{}@s.whatsapp.net", digits(number))
}

/// Two client parties with one trade each and a saved contact number each.
struct Parties {
    a: i64,
    b: i64,
    a_name: String,
    b_name: String,
    a_number: String,
}

fn parties(core: &Core) -> R<Parties> {
    let a = core.create_party(Role::Client)?;
    let b = core.create_party(Role::Client)?;
    let a_number = fresh_number();
    core.add_contact(a, &a_number, &format!("u331-{:016x}", random_u64()))?;
    core.add_contact(b, &fresh_number(), &format!("u331-{:016x}", random_u64()))?;
    trade(a, "sell", 10 * KG, Some("2026-12-10"))?;
    trade(b, "buy", 5 * KG, Some("2026-12-11"))?;
    Ok(Parties {
        a,
        b,
        a_name: party_name(a)?,
        b_name: party_name(b)?,
        a_number,
    })
}

// ---------------------------------------------------------------- WA

/// Sends `text` from `from_jid` in `chat_jid` and returns the reply text
/// (every new message to that chat, joined).
fn ask(stub: &Stub, chat_jid: &str, from_jid: &str, text: &str) -> R<String> {
    let dest = vec![chat_jid.to_string()];
    let before = stub.sends_to(&dest)?.len();
    stub.inbound(
        &format!("u331-{:016x}", random_u64()),
        chat_jid,
        from_jid,
        text,
        None,
    )?;
    for _ in 0..WAIT_POLLS {
        if stub.sends_to(&dest)?.len() > before {
            thread::sleep(SETTLE);
            let sends = stub.sends_to(&dest)?;
            return Ok(sends
                .get(before..)
                .unwrap_or_default()
                .iter()
                .filter_map(|s| s.message.clone())
                .collect::<Vec<_>>()
                .join("\n"));
        }
        thread::sleep(POLL);
    }
    fail(format!("no WA reply in {chat_jid} to {text:?} within 20 s"))
}

fn expect_help(reply: &str, what: &str) -> R<()> {
    if !reply.contains(HELP_HEAD) || TOKENS.iter().any(|t| !reply.contains(t)) {
        return fail(format!(
            "{what}: want help listing the 4 tokens, got {reply:?}"
        ));
    }
    if reply.contains(REPORT_HEAD) || reply.contains("2026") && reply.contains("400") {
        return fail(format!(
            "{what}: help reply carries a report or a 400: {reply:?}"
        ));
    }
    Ok(())
}

/// A report naming every party in `shown` and none in `hidden`.
fn expect_report(reply: &str, shown: &[&str], hidden: &[&str], what: &str) -> R<()> {
    if !reply.contains(REPORT_HEAD) || !reply.contains(GRAND_HEAD) {
        return fail(format!("{what}: want a report, got {reply:?}"));
    }
    if let Some(n) = shown.iter().find(|n| !reply.contains(**n)) {
        return fail(format!("{what}: {n} missing from {reply:?}"));
    }
    if let Some(n) = hidden.iter().find(|n| reply.contains(**n)) {
        return fail(format!("{what}: {n} must not be shown: {reply:?}"));
    }
    Ok(())
}

/// A reply with no report data, no party name and no help text (2027, 3007).
fn expect_no_data(reply: &str, names: &[&str], what: &str) -> R<()> {
    if reply.trim().is_empty()
        || reply.contains(REPORT_HEAD)
        || reply.contains(GRAND_HEAD)
        || reply.contains(HELP_HEAD)
        || names.iter().any(|n| reply.contains(n))
    {
        return fail(format!(
            "{what}: want a refusal with no data, got {reply:?}"
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------- R7, R8

#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn r7_date_params_in_query_are_400_2026() -> R<()> {
    let ctx = setup()?;
    for p in DATE_PARAMS {
        let resp = report(&ctx.core, &format!("{p}=2026-12-01"), &[], None)?;
        expect_problem(
            &resp,
            400,
            2026,
            "PENDING_DELIVERY_PARAM",
            &format!("query {p}"),
        )?;
    }
    Ok(())
}

#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn r7_date_param_in_header_and_body_are_400_2026() -> R<()> {
    let ctx = setup()?;
    let resp = report(&ctx.core, "", &[("as_of", "2026-12-01".to_string())], None)?;
    expect_problem(&resp, 400, 2026, "PENDING_DELIVERY_PARAM", "header as_of")?;
    let body = obj(vec![("from", Value::from("2026-12-01"))]);
    let resp = report(&ctx.core, "", &[], Some(&body))?;
    expect_problem(&resp, 400, 2026, "PENDING_DELIVERY_PARAM", "body from")
}

#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn r8_party_params_are_400_2026_with_no_b_data() -> R<()> {
    let ctx = setup()?;
    let p = parties(&ctx.core)?;
    for key in ["party_id", "counterparty_id"] {
        let resp = report(&ctx.core, &format!("{key}={}", p.b), &[], None)?;
        expect_problem(&resp, 400, 2026, "PENDING_DELIVERY_PARAM", key)?;
        if resp.text().contains(&p.b_name) {
            return fail(format!("{key}: 400 body names party B"));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- R15

#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn r15_wa_free_text_gets_help_not_400() -> R<()> {
    let ctx = setup()?;
    let p = parties(&ctx.core)?;
    let me = dm(&p.a_number);
    for text in ["hello, what is pending?", "pending delivery 2026-12-01"] {
        let reply = ask(&ctx.stub, &me, &me, text)?;
        expect_help(&reply, text)?;
    }
    Ok(())
}

#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn r15_wa_each_accepted_token_gets_a_report() -> R<()> {
    let ctx = setup()?;
    let p = parties(&ctx.core)?;
    let me = dm(&p.a_number);
    for token in TOKENS {
        let reply = ask(&ctx.stub, &me, &me, token)?;
        expect_report(&reply, &[&p.a_name], &[&p.b_name], token)?;
    }
    Ok(())
}

// ---------------------------------------------------------------- R9-R11b

#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn r9_wa_own_number_gets_own_party_only() -> R<()> {
    let ctx = setup()?;
    let p = parties(&ctx.core)?;
    let me = dm(&p.a_number);
    let reply = ask(&ctx.stub, &me, &me, "pending delivery")?;
    expect_report(&reply, &[&p.a_name], &[&p.b_name], "R9 A's number")
}

#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn r10_wa_number_of_two_parties_is_2027() -> R<()> {
    let ctx = setup()?;
    let p = parties(&ctx.core)?;
    let shared = fresh_number();
    ctx.core
        .add_contact(p.a, &shared, &format!("u331-{:016x}", random_u64()))?;
    ctx.core
        .add_contact(p.b, &shared, &format!("u331-{:016x}", random_u64()))?;
    let me = dm(&shared);
    let reply = ask(&ctx.stub, &me, &me, "pending delivery")?;
    expect_no_data(&reply, &[&p.a_name, &p.b_name], "R10 shared number")
}

#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn r11_wa_unknown_number_outside_lks_group_is_2027() -> R<()> {
    let ctx = setup()?;
    let p = parties(&ctx.core)?;
    let group = plain_group();
    let reply = ask(&ctx.stub, &group, &dm(&fresh_number()), "pending delivery")?;
    expect_no_data(
        &reply,
        &[&p.a_name, &p.b_name],
        "R11 unknown number, plain group",
    )
}

#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn r11_wa_unknown_number_in_lks_group_gets_all_parties() -> R<()> {
    let ctx = setup()?;
    let p = parties(&ctx.core)?;
    let group = lks_group()?;
    let reply = ask(&ctx.stub, &group, &dm(&fresh_number()), "pending delivery")?;
    expect_report(
        &reply,
        &[&p.a_name, &p.b_name],
        &[],
        "R11 unknown number, lks_group",
    )
}

#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn r11b_wa_own_number_in_lks_group_gets_own_party_only() -> R<()> {
    let ctx = setup()?;
    let p = parties(&ctx.core)?;
    let group = lks_group()?;
    let reply = ask(&ctx.stub, &group, &dm(&p.a_number), "pending delivery")?;
    expect_report(&reply, &[&p.a_name], &[&p.b_name], "R11b A in lks_group")
}

// ---------------------------------------------------------------- PRD fixture

#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn prd_fixture_end_to_end() -> R<()> {
    let ctx = setup()?;
    let a = ctx.core.create_party(Role::Client)?;
    let b = ctx.core.create_party(Role::Client)?;
    let a_number = fresh_number();
    ctx.core
        .add_contact(a, &a_number, &format!("u331-{:016x}", random_u64()))?;
    // A sells 100 with 35 delivered: 60 on 12-10 (35 delivered), 35 on 12-15, 'No date' 5.
    let dated = trade(a, "sell", 60 * KG, Some("2026-12-10"))?;
    deliver(dated, 20 * KG)?;
    deliver(dated, 15 * KG)?;
    trade(a, "sell", 35 * KG, Some("2026-12-15"))?;
    trade(a, "sell", 5 * KG, None)?;
    // A buys 30 apart; B sells 50 with 10 delivered.
    trade(a, "buy", 10 * KG, Some("2026-12-11"))?;
    trade(a, "buy", 20 * KG, Some("2026-12-20"))?;
    let b_sell = trade(b, "sell", 50 * KG, Some("2026-12-12"))?;
    deliver(b_sell, 10 * KG)?;
    // FR-56 short close: 7 booked, 6.8 delivered, CR-034 stamp of 0.2.
    let short = trade(a, "sell", 7 * KG, Some("2026-12-10"))?;
    deliver(short, 68 * KG / 10)?;
    db::query(&stamp_sql(short, 2 * KG / 10))?;
    let (a_name, b_name) = (party_name(a)?, party_name(b)?);

    // WA: A asks and gets only A, the short trade absent, 'No date' last.
    let me = dm(&a_number);
    let reply = ask(&ctx.stub, &me, &me, "pending delivery")?;
    expect_report(&reply, &[&a_name], &[&b_name], "PRD WA A")?;
    for want in [
        "100.0000",
        "35.0000",
        "65.0000",
        "2026-12-10: 25.0000",
        "2026-12-15: 35.0000",
        "No date: 5.0000",
    ] {
        if !reply.contains(want) {
            return fail(format!("PRD WA A: {want:?} missing from {reply:?}"));
        }
    }
    if reply.contains("107.0000") || reply.contains("25.2000") {
        return fail(format!(
            "PRD WA A: the short-closed trade is counted: {reply:?}"
        ));
    }
    match (reply.find("2026-12-15: "), reply.find("No date: ")) {
        (Some(d), Some(n)) if n > d => {}
        _ => return fail(format!("PRD WA A: 'No date' is not last: {reply:?}")),
    }

    // HTTP (staff): A and B, grand per side = the sum of that side's sections.
    let body = staff_report(&ctx.core)?;
    let a_sell = section(&body, a, "sell")?;
    let got = (
        qty(a_sell, "booked")?,
        qty(a_sell, "delivered")?,
        qty(a_sell, "pending")?,
    );
    if got != (100 * KG, 35 * KG, 65 * KG) {
        return fail(format!(
            "PRD HTTP A sell (booked, delivered, pending) = {got:?}"
        ));
    }
    if qty(section(&body, a, "buy")?, "pending")? != 30 * KG {
        return fail("PRD HTTP A buy pending is not 30 kg");
    }
    if qty(section(&body, b, "sell")?, "pending")? != 40 * KG {
        return fail("PRD HTTP B sell pending is not 40 kg");
    }
    for side in ["buy", "sell"] {
        let mut sum = 0;
        for s in array(&body, "sections")? {
            if s.get("side").and_then(Value::as_str) == Some(side) {
                sum += qty(s, "pending")?;
            }
        }
        let grand = array(&body, "grand")?
            .iter()
            .find(|g| g.get("side").and_then(Value::as_str) == Some(side))
            .ok_or_else(|| E2eError(format!("no {side} grand")))?;
        if qty(grand, "pending")? != sum {
            return fail(format!("PRD HTTP {side}: grand != sum of sections {sum}"));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- 3007

#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn timeout_3007_on_http_and_wa() -> R<()> {
    let ctx = setup()?;
    let p = parties(&ctx.core)?;
    // An admin session holds ACCESS EXCLUSIVE on trade for 10 s, past the 2 s statement timeout.
    let holder = thread::spawn(|| {
        db::query("BEGIN; LOCK TABLE trade IN ACCESS EXCLUSIVE MODE; SELECT pg_sleep(10); COMMIT;")
    });
    let held = "SELECT count(*) FROM pg_locks l JOIN pg_class c ON c.oid = l.relation \
                WHERE c.relname = 'trade' AND l.mode = 'AccessExclusiveLock' AND l.granted";
    let mut locked = false;
    for _ in 0..WAIT_POLLS {
        if scalar(held)? > 0 {
            locked = true;
            break;
        }
        thread::sleep(POLL);
    }
    if !locked {
        return fail("the trade lock was never granted");
    }

    let resp = report(&ctx.core, "", &[], None)?;
    expect_problem(&resp, 503, 3007, "STATEMENT_TIMEOUT", "HTTP under lock")?;

    let me = dm(&p.a_number);
    let reply = ask(&ctx.stub, &me, &me, "pending delivery")?;
    expect_no_data(&reply, &[&p.a_name, &p.b_name], "WA under lock")?;
    if !reply.to_lowercase().contains("try") {
        return fail(format!("WA under lock: want the retry text, got {reply:?}"));
    }
    holder
        .join()
        .map_err(|_| E2eError("lock holder thread panicked".into()))??;
    Ok(())
}
