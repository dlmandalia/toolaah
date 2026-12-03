//! U3.29 tests: FR-150..156 and G7 conditions 2, 4, 8
//! (`04-lld/09-delta-v048-table.md` §2, §3, §5).
//!
//! Sends are counted on the fake WA bridge only (`Stub::sends`), as sends
//! with a `seq` above a baseline taken before the act, filtered to the JIDs
//! `dest_jid` classes `dipen_admin` (FR-150 "private Dipen messages") or
//! `lks_group`. Every "0 sends" / "no second send" claim is checked with
//! `hold_steady` only after the row is seen in its target state.
//!
//! Stack tests are `#[ignore]`d under a plain `cargo test`; run them with
//! the stack up: `docker compose -f compose.test.yml up -d --wait`, then
//! `cargo test -p toolaah-e2e invoice_query:: -- --ignored`. The helper
//! unit tests at the bottom always run.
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

use super::api::{
    self, Bridge, DIPEN_ADMIN, DestJid, Escalated, Iq, LKS_GROUP, Pulled, QeRow, Reply, int,
    is_escalate_event, jids_of, max_seq, money_fields, parse_escalated, prompt_names_pair,
    sends_to_jids,
};
use super::faults::{self, BRIDGE, DestGuard, GOWA_STUB, STANDBY, ServiceGuard};
use crate::outbound::StackLock;
use crate::outbound::api::{Core, E2eError, R, Role, Send, Stub, digits, fail, fresh_number, random_u64};
use crate::outbound::json::Value;
use crate::stack::{RetryPolicy, SERVICES, wait_healthy};

const POLL: Duration = Duration::from_millis(100);
/// 20 s for something that must happen soon (a state, an ask, a banner).
const WAIT_POLLS: u32 = 200;
/// 60 s for the 10 s lease + sweeper, or a WA-down send to give up.
const LONG_POLLS: u32 = 600;
/// 5 s during which something must not happen (sweeper cadence <= 1 s).
const SETTLE_POLLS: u32 = 50;
const TIMEOUT: Duration = Duration::from_secs(5);
/// Fault calls wait out core's own COMMIT / quorum deadline.
const FAULT_TIMEOUT: Duration = Duration::from_secs(60);

/// S111 net rate (MCX 1,53,752 + premium -300) in paise, invoice 82.
const NET_82_PAISE: i64 = 15_345_200;
/// Invoice 83 net rate (api §3 example: 1,53,452.00 -> 1,53,414.88).
const NET_83_PAISE: i64 = 15_341_488;
/// FR-124 cut: 35 kg (qty e4) at square-off MCX 1,52,739 -> DN (golden
/// 35 x (153752 - 152739) = 35,455; `05-delta-v027-notes.md` §3).
const CUT_QTY_E4: i64 = 350_000;
const CUT_SQOFF_PAISE: i64 = 15_273_900;

struct Ctx {
    _lock: StackLock,
    core: Core,
    iq: Iq,
    stub: Stub,
    core_addr: SocketAddr,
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
        iq: Iq {
            addr: core_addr,
            timeout: TIMEOUT,
        },
        stub: Stub {
            addr: addr("toolaah-gowa-stub")?,
            timeout: TIMEOUT,
        },
        core_addr,
    })
}

impl Ctx {
    fn bridge(&self) -> R<Bridge> {
        Bridge::new(self.core_addr, TIMEOUT)
    }

    fn slow(&self) -> Iq {
        self.iq.with_timeout(FAULT_TIMEOUT)
    }
}

/// Polls `f` until it yields `Some`, up to `polls`.
fn wait_for<T>(what: &str, polls: u32, mut f: impl FnMut() -> R<Option<T>>) -> R<T> {
    let mut last_err = None;
    for _ in 0..polls {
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

fn key(tag: &str) -> String {
    format!("ho-{tag}-{:016x}", random_u64())
}

fn dest(cx: &Ctx) -> R<Vec<DestJid>> {
    cx.iq.dest_jids()
}

/// JIDs classed `dipen_admin`; an escalate needs at least one.
fn dipen_jids(cx: &Ctx) -> R<Vec<String>> {
    let j = jids_of(&dest(cx)?, DIPEN_ADMIN);
    if j.is_empty() {
        return fail("dest_jid has no dipen_admin row (seed missing)");
    }
    Ok(j)
}

fn lks_jids(cx: &Ctx) -> R<Vec<String>> {
    let j = jids_of(&dest(cx)?, LKS_GROUP);
    if j.is_empty() {
        return fail("dest_jid has no lks_group row (seed missing)");
    }
    Ok(j)
}

fn seq_now(cx: &Ctx) -> R<i64> {
    Ok(max_seq(&cx.stub.sends()?))
}

fn sends_since(cx: &Ctx, seq0: i64) -> R<Vec<Send>> {
    Ok(cx.stub.sends()?.into_iter().filter(|s| s.seq > seq0).collect())
}

/// 0 sends to `jids` with `seq > seq0`.
fn no_sends_to(cx: &Ctx, jids: &[String], seq0: i64, why: &str) -> R<()> {
    let hits = sends_to_jids(&sends_since(cx, seq0)?, jids);
    if hits.is_empty() {
        Ok(())
    } else {
        fail(format!(
            "{why}: expected 0 sends to {jids:?}, fake WA bridge recorded {}: {hits:?}",
            hits.len()
        ))
    }
}

/// An OPEN ask raised by one group query through the stub's inbound
/// webhook (FR-150: one ask row per group query).
fn raise_group_ask(cx: &Ctx) -> R<i64> {
    let group = lks_jids(cx)?
        .into_iter()
        .next()
        .ok_or_else(|| E2eError("no lks_group JID".into()))?;
    let msg_id = format!("HOQ{:016X}", random_u64());
    let from = format!("{}@s.whatsapp.net", digits(&fresh_number()));
    let text = format!(
        "{msg_id}: Dipen bhai, 32 peti silver ka dispatch kab hoga? Sushwani wala order"
    );
    cx.stub.inbound(&msg_id, &group, &from, &text, None)?;
    wait_for(&format!("an OPEN ask for group query {msg_id}"), WAIT_POLLS, || {
        cx.iq.ask_for_msg(&msg_id)
    })
}

fn escalate_ok(iq: &Iq, ask: i64, k: &str) -> R<Escalated> {
    let v = iq.escalate(ask, k)?.expect(200, None)?;
    parse_escalated(&v)
}

fn one_banner(cx: &Ctx, ask: i64) -> R<()> {
    let b = cx.iq.banners_for(ask)?;
    if b.len() == 1 {
        Ok(())
    } else {
        fail(format!("ask {ask}: expected exactly 1 banner, got {}: {b:?}", b.len()))
    }
}

fn escalate_events(cx: &Ctx, ask: i64) -> R<usize> {
    Ok(cx.iq.events("ask", ask)?.iter().filter(|e| is_escalate_event(e)).count())
}

fn rows(cx: &Ctx, ask: i64) -> R<Vec<QeRow>> {
    let mut r = cx.iq.qe_rows(ask)?;
    r.sort_by_key(|x| x.id);
    Ok(r)
}

/// Rows never back at NEW and never DEAD (T7, table §2).
fn never_new_or_dead(rs: &[QeRow]) -> R<()> {
    match rs.iter().find(|r| r.state == "NEW" || r.state == "DEAD") {
        Some(r) => fail(format!("query_escalate row {} is {} (must never be NEW again or DEAD): {rs:?}", r.id, r.state)),
        None => Ok(()),
    }
}

fn row_state(cx: &Ctx, ask: i64, id: i64) -> R<String> {
    rows(cx, ask)?
        .into_iter()
        .find(|r| r.id == id)
        .map(|r| r.state)
        .ok_or_else(|| E2eError(format!("outbox row {id} not listed for ask {ask}")))
}

/// Acting as the bridge: pulls until an item of this ask is claimed. Rows
/// are read after the pull so a retry row inserted meanwhile still matches.
fn claim(cx: &Ctx, br: &Bridge, ask: i64) -> R<Pulled> {
    wait_for(&format!("a claimable query_escalate row for ask {ask}"), WAIT_POLLS, || {
        let pulled = br.pull(1_000)?;
        let ids: Vec<i64> = rows(cx, ask)?.iter().map(|r| r.id).collect();
        Ok(pulled
            .into_iter()
            .find(|p| p.ask_id == Some(ask) || ids.contains(&p.id)))
    })
}

fn not_2xx(r: Reply) -> R<()> {
    if r.is_success() {
        fail(format!("{} must not succeed (no clerk resend, R3-3): {} {}", r.what, r.status, r.body))
    } else {
        Ok(())
    }
}

/// No clerk resend from HELD/UNKNOWN (R3-3, table §2/§4), then the real
/// bridge back and 0 Dipen sends over the settle window.
fn assert_no_clerk_resend(
    cx: &Ctx,
    ask: i64,
    first: &Escalated,
    target: &str,
    bridge: ServiceGuard,
    dipen: &[String],
    seq0: i64,
) -> R<()> {
    let snap = rows(cx, ask)?;
    if !snap.iter().any(|r| r.state == target) {
        return fail(format!("ask {ask}: no row in {target}: {snap:?}"));
    }
    never_new_or_dead(&snap)?;
    let row_id = snap
        .iter()
        .find(|r| r.state == target)
        .map(|r| r.id)
        .ok_or_else(|| E2eError("target row".into()))?;

    not_2xx(cx.iq.req("POST", &format!("/v1/asks/{ask}/resend"), None, Some(&api::obj(vec![("actor", api::UI_ACTOR.into())])))?)?;
    not_2xx(cx.iq.req("POST", &format!("/v1/wa/outbox/{row_id}/resend"), None, Some(&api::obj(vec![("actor", api::UI_ACTOR.into())])))?)?;

    let again = escalate_ok(&cx.iq, ask, &key("retap"))?;
    if &again != first {
        return fail(format!("re-tap must return the NFR-17 first result {first:?}, got {again:?}"));
    }
    if rows(cx, ask)? != snap {
        return fail(format!("probes / re-tap changed the outbox rows: before {snap:?}, after {:?}", rows(cx, ask)?));
    }
    one_banner(cx, ask)?;

    bridge.restore()?;
    hold_steady(|| {
        let now = rows(cx, ask)?;
        if now != snap {
            return fail(format!("rows moved after restore: before {snap:?}, now {now:?}"));
        }
        no_sends_to(cx, dipen, seq0, "no clerk resend / no auto-send")
    })
}

// ---------------------------------------------------------------------
// Invoice fixtures (S111)
// ---------------------------------------------------------------------

struct Pair {
    trade: i64,
    old: i64,
    new: i64,
    old_no: String,
    new_no: String,
}

/// DN on the booking: `(settlement_id, dn_id)`.
type Dn = (i64, i64);

/// S111 booking -> invoice 82 CURRENT -> (optional ISSUED DN on the booking,
/// settled while 82 is current) -> invoice 83 RECEIVED. Invoice numbers
/// carry a run tag (`<tag>/82`) because `(issuer, no, fy)` is unique and the
/// stack DB is not reset between runs.
fn s111_pair(cx: &Ctx, with_dn: bool) -> R<(Pair, Option<Dn>)> {
    let party = cx.core.create_party(Role::Client)?;
    let trade = cx.core.complete_trade(party)?;
    let issuer = cx.iq.issuer_id()?;
    let tag = format!("HO{:06X}", random_u64() & 0xFF_FFFF);
    let old_no = format!("{tag}/82");
    let new_no = format!("{tag}/83");

    let old = cx.iq.ingest(issuer, &old_no, party, trade, NET_82_PAISE)?;
    let v = cx.iq.invoice(old)?.version;
    let cur = cx.iq.make_current(old, v)?.expect(200, None)?;
    if cur.get("status").and_then(Value::as_str) != Some("CURRENT") {
        return fail(format!("first-CURRENT of {old_no} did not answer CURRENT: {cur}"));
    }
    let dn = if with_dn { Some(issue_dn(cx, trade)?) } else { None };
    let new = cx.iq.ingest(issuer, &new_no, party, trade, NET_83_PAISE)?;
    let pair = Pair {
        trade,
        old,
        new,
        old_no,
        new_no,
    };
    states(cx, &pair, "CURRENT", "RECEIVED")?;
    Ok((pair, dn))
}

fn issue_dn(cx: &Ctx, trade: i64) -> R<Dn> {
    let ask = cx.iq.qty_cut(trade, CUT_QTY_E4, CUT_SQOFF_PAISE)?;
    cx.iq.answer_confirm(ask)?;
    let settlement = wait_for(&format!("a settlement for trade {trade}"), WAIT_POLLS, || {
        Ok(cx.iq.settlements_for(trade)?.first().and_then(|s| s.get("id").and_then(int)))
    })?;
    let dn = wait_for(&format!("an ISSUED DN for settlement {settlement}"), WAIT_POLLS, || {
        Ok(cx
            .iq
            .dns_for_settlement(settlement)?
            .into_iter()
            .find(|n| n.get("status").and_then(Value::as_str) == Some("ISSUED"))
            .and_then(|n| n.get("id").and_then(int)))
    })?;
    Ok((settlement, dn))
}

fn states(cx: &Ctx, p: &Pair, old_s: &str, new_s: &str) -> R<()> {
    let o = cx.iq.invoice(p.old)?;
    let n = cx.iq.invoice(p.new)?;
    if o.status == old_s && n.status == new_s {
        Ok(())
    } else {
        fail(format!(
            "expected {} {old_s} / {} {new_s}, got {} / {}",
            p.old_no, p.new_no, o.status, n.status
        ))
    }
}

fn versions(cx: &Ctx, p: &Pair) -> R<(i64, i64)> {
    Ok((cx.iq.invoice(p.old)?.version, cx.iq.invoice(p.new)?.version))
}

fn prompt(cx: &Ctx, p: &Pair) -> R<String> {
    let (status, token, text) = cx.iq.bind_prompt(p.new, p.old)?;
    if status != 201 {
        return fail(format!("first FR-156 prompt must be 201, got {status}"));
    }
    if !prompt_names_pair(&text, &p.new_no, &p.old_no) {
        return fail(format!(
            "FR-156 prompt must read `Inv {} replaces {}?`, got `{text}`",
            p.new_no, p.old_no
        ));
    }
    Ok(token)
}

/// 200 `{old:'SUPERSEDED', new:'CURRENT', adjust_id?}` -> adjust id.
fn confirmed(r: Reply) -> R<Option<i64>> {
    let v = r.expect(200, None)?;
    if v.get("old").and_then(Value::as_str) != Some("SUPERSEDED")
        || v.get("new").and_then(Value::as_str) != Some("CURRENT")
    {
        return fail(format!("confirm reply must be old SUPERSEDED / new CURRENT: {v}"));
    }
    Ok(v.get("adjust_id").and_then(int))
}

fn adjust_count(cx: &Ctx, p: &Pair) -> R<usize> {
    Ok(cx.iq.adjusts(p.old, p.new)?.len())
}

/// FR-152/154 end state: one supersede, one adjust.
fn one_supersede_one_adjust(cx: &Ctx, p: &Pair) -> R<()> {
    states(cx, p, "SUPERSEDED", "CURRENT")?;
    let n = adjust_count(cx, p)?;
    if n == 1 {
        Ok(())
    } else {
        fail(format!("expected exactly 1 invoice_adjust {}->{}, got {n}", p.old_no, p.new_no))
    }
}

/// State unchanged and 0 CAS: statuses, versions, no adjust.
fn untouched(cx: &Ctx, p: &Pair, v0: (i64, i64), why: &str) -> R<()> {
    states(cx, p, "CURRENT", "RECEIVED").map_err(|e| E2eError(format!("{why}: {e}")))?;
    let v = versions(cx, p)?;
    if v != v0 {
        return fail(format!("{why}: invoice versions moved {v0:?} -> {v:?} (expected 0 CAS)"));
    }
    let n = adjust_count(cx, p)?;
    if n != 0 {
        return fail(format!("{why}: expected 0 invoice_adjust, got {n}"));
    }
    Ok(())
}

// ---------------------------------------------------------------------
// 6.1 S111 82/83 (G7-8; FR-152, FR-153, FR-154)
// ---------------------------------------------------------------------

/// G7-8 / FR-152, FR-153, FR-154: S111 82 -> 83 confirm. 82 SUPERSEDED, 83
/// CURRENT; the DN's stored ref is 83 ("adjusted in invoice 83"); exactly
/// one adjust, repeat confirm = first result; posted trade / settlement /
/// DN / invoice amounts unchanged.
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn s111_82_83_supersede() -> R<()> {
    let cx = setup()?;
    let (p, dn) = s111_pair(&cx, true)?;
    let (settlement, dn) = dn.ok_or_else(|| E2eError("DN fixture".into()))?;

    let before = (
        money_fields(&cx.iq.trade(p.trade)?),
        money_fields(&cx.iq.settlement(settlement)?),
        money_fields(&cx.iq.note(dn)?),
        money_fields(&cx.iq.invoice(p.old)?.raw),
    );
    if before.2.is_empty() || before.1.is_empty() {
        return fail(format!("settlement / DN reads carry no amount fields: {before:?}"));
    }

    let token = prompt(&cx, &p)?;
    let k = key("confirm");
    let adjust = confirmed(cx.iq.confirm(p.old, p.new, &token, versions(&cx, &p)?, &k)?)?;
    one_supersede_one_adjust(&cx, &p)?;

    let note = cx.iq.note(dn)?;
    if note.get("status").and_then(Value::as_str) != Some("ADJUSTED") {
        return fail(format!("DN {dn} must be ADJUSTED after confirm: {note}"));
    }
    if note.get("adjusted_in_invoice_id").and_then(int) != Some(p.new) {
        return fail(format!(
            "DN {dn} must read `adjusted in invoice {}` (stored ref = invoice {}): {note}",
            p.new_no, p.new
        ));
    }

    // NFR-17: the same confirm again returns the first result, one adjust.
    let again = confirmed(cx.iq.confirm(p.old, p.new, &token, versions(&cx, &p)?, &k)?)?;
    if again != adjust {
        return fail(format!("repeat confirm adjust_id {again:?} != first {adjust:?}"));
    }
    let again2 = confirmed(cx.iq.confirm(p.old, p.new, &token, versions(&cx, &p)?, &key("confirm2"))?)?;
    if again2 != adjust {
        return fail(format!("repeat confirm (new key, same pair) adjust_id {again2:?} != first {adjust:?}"));
    }
    one_supersede_one_adjust(&cx, &p)?;
    if cx.iq.note(dn)?.get("adjusted_in_invoice_id").and_then(int) != Some(p.new) {
        return fail("DN pointer moved on repeat confirm");
    }

    let after = (
        money_fields(&cx.iq.trade(p.trade)?),
        money_fields(&cx.iq.settlement(settlement)?),
        money_fields(&cx.iq.note(dn)?),
        money_fields(&cx.iq.invoice(p.old)?.raw),
    );
    if after != before {
        return fail(format!("posted amounts rewritten (FR-154):\nbefore {before:?}\nafter  {after:?}"));
    }
    Ok(())
}

// ---------------------------------------------------------------------
// 6.2 FR-156 prompt without confirm (FR-155, FR-156)
// ---------------------------------------------------------------------

/// FR-155 / FR-156: the prompt alone never binds; a wrong or other-pair
/// token is 409 2023 with 0 CAS.
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn fr156_prompt_without_confirm_no_supersede() -> R<()> {
    let cx = setup()?;
    let (p, _) = s111_pair(&cx, false)?;
    let v0 = versions(&cx, &p)?;
    let token = prompt(&cx, &p)?;

    // Prompt does no CAS (txn §6) and a repeat gives the same token.
    let (status, again, _) = cx.iq.bind_prompt(p.new, p.old)?;
    if status != 200 || again != token {
        return fail(format!("repeat prompt must be 200 with the same token, got {status} / same={}", again == token));
    }
    hold_steady(|| untouched(&cx, &p, v0, "prompt without confirm (FR-155)"))?;

    // Wrong token.
    cx.iq
        .confirm(p.old, p.new, &format!("bogus-{:016x}", random_u64()), v0, &key("bad"))?
        .expect(409, Some(2023))?;
    untouched(&cx, &p, v0, "confirm with a wrong token")?;

    // A real token for another pair (84 replaces 82) does not bind 82->83.
    let issuer = cx.iq.issuer_id()?;
    let trade_v = cx.iq.invoice(p.old)?.raw;
    let party = trade_v
        .get("party_id")
        .and_then(int)
        .ok_or_else(|| E2eError(format!("invoice read without party_id: {trade_v}")))?;
    let other_no = p.new_no.replace("/83", "/84");
    let other = cx.iq.ingest(issuer, &other_no, party, p.trade, NET_83_PAISE)?;
    let (_, other_token, _) = cx.iq.bind_prompt(other, p.old)?;
    cx.iq
        .confirm(p.old, p.new, &other_token, v0, &key("other"))?
        .expect(409, Some(2023))?;
    untouched(&cx, &p, v0, "confirm with another pair's token")?;
    if cx.iq.invoice(other)?.status != "RECEIVED" {
        return fail("invoice 84 must stay RECEIVED (prompt alone never binds)");
    }
    Ok(())
}

// ---------------------------------------------------------------------
// 6.3 0 private Dipen messages (FR-150)
// ---------------------------------------------------------------------

/// FR-150: a group query plus the S111 invoice flow send 0 messages to any
/// `dipen_admin` JID; every send they cause goes to an `lks_group` JID; the
/// query is never auto-escalated.
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn zero_private_dipen_msgs() -> R<()> {
    let cx = setup()?;
    let dipen = dipen_jids(&cx)?;
    let lks = lks_jids(&cx)?;
    let seq0 = seq_now(&cx)?;

    let ask = raise_group_ask(&cx)?;
    let (p, _) = s111_pair(&cx, false)?;
    let token = prompt(&cx, &p)?;
    confirmed(cx.iq.confirm(p.old, p.new, &token, versions(&cx, &p)?, &key("c"))?)?;
    one_supersede_one_adjust(&cx, &p)?;

    hold_steady(|| {
        no_sends_to(&cx, &dipen, seq0, "FR-150 group query + invoice flow")?;
        let lks_digits: Vec<String> = lks.iter().map(|j| digits(j)).collect();
        let stray: Vec<Send> = sends_since(&cx, seq0)?
            .into_iter()
            .filter(|s| !lks_digits.contains(&digits(&s.phone)))
            .collect();
        if !stray.is_empty() {
            return fail(format!("sends outside the LKS group (FR-150, no supplier notify): {stray:?}"));
        }
        let r = rows(&cx, ask)?;
        if !r.is_empty() {
            return fail(format!("group query {ask} was escalated without a tap: {r:?}"));
        }
        Ok(())
    })
}

// ---------------------------------------------------------------------
// 6.4 Two taps = 1 banner (G7-4)
// ---------------------------------------------------------------------

/// G7-4 / FR-151: two escalate taps (sequential, then concurrent) both 200
/// with the same result; 1 banner, 1 FR-2 escalate record, 1 outbox row.
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn two_taps_one_banner() -> R<()> {
    let cx = setup()?;
    dipen_jids(&cx)?;

    let seq_ask = raise_group_ask(&cx)?;
    let a = escalate_ok(&cx.iq, seq_ask, &key("tap1"))?;
    let b = escalate_ok(&cx.iq, seq_ask, &key("tap2"))?;
    if a != b {
        return fail(format!("second tap must return the first result {a:?}, got {b:?}"));
    }

    let con_ask = raise_group_ask(&cx)?;
    let iq = cx.iq;
    let (x, y) = thread::scope(|s| {
        let h1 = s.spawn(move || escalate_ok(&iq, con_ask, &key("ctap1")));
        let h2 = s.spawn(move || escalate_ok(&iq, con_ask, &key("ctap2")));
        (
            h1.join().unwrap_or_else(|_| fail("tap thread panicked")),
            h2.join().unwrap_or_else(|_| fail("tap thread panicked")),
        )
    });
    let (x, y) = (x?, y?);
    if x != y {
        return fail(format!("concurrent taps returned different results {x:?} / {y:?}"));
    }

    for (ask, res) in [(seq_ask, &a), (con_ask, &x)] {
        one_banner(&cx, ask)?;
        let r = rows(&cx, ask)?;
        if r.len() != 1 || r[0].id != res.outbox_id {
            return fail(format!("ask {ask}: expected 1 query_escalate row {}, got {r:?}", res.outbox_id));
        }
        let n = escalate_events(&cx, ask)?;
        if n != 1 {
            return fail(format!("ask {ask}: expected 1 FR-2 escalate record, got {n}"));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------
// 6.5 WA down (G7-4)
// ---------------------------------------------------------------------

/// G7-4 / FR-151: GOWA down behind the real bridge: banner present, row
/// ends UNKNOWN or HELD (never DEAD); after GOWA is back, 0 sends to
/// Dipen and the row never returns to NEW.
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn wa_down_banner_no_auto_send_after_unknown() -> R<()> {
    let cx = setup()?;
    let dipen = dipen_jids(&cx)?;
    let ask = raise_group_ask(&cx)?;
    let seq_before = seq_now(&cx)?;

    let stub_down = ServiceGuard::stop(GOWA_STUB)?;
    let e = escalate_ok(&cx.iq, ask, &key("tap"))?;
    one_banner(&cx, ask)?;
    let settled = wait_for(&format!("escalate row {} UNKNOWN or HELD", e.outbox_id), LONG_POLLS, || {
        let r = rows(&cx, ask)?;
        let done = !r.is_empty()
            && r.iter().any(|x| x.state == "UNKNOWN" || x.state == "HELD")
            && r.iter().all(|x| matches!(x.state.as_str(), "UNKNOWN" | "HELD" | "FAILED_PRESEND"));
        Ok(done.then_some(r))
    })?;
    stub_down.restore()?;

    // The stub's log may restart empty; then every send counts.
    let seq0 = if seq_now(&cx)? >= seq_before { seq_before } else { 0 };
    one_banner(&cx, ask)?;
    hold_steady(|| {
        let now = rows(&cx, ask)?;
        never_new_or_dead(&now)?;
        if now != settled {
            return fail(format!("rows moved after WA came back: {settled:?} -> {now:?}"));
        }
        no_sends_to(&cx, &dipen, seq0, "0 auto-send after UNKNOWN/HELD")
    })
}

// ---------------------------------------------------------------------
// 6.6 Empty destination (G7-4, R2-1)
// ---------------------------------------------------------------------

/// G7-4 / R2-1: no `dipen_admin` dest: banner present, the handoff takes
/// the row CLAIMED -> UNKNOWN (never left NEW), 0 sends.
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn empty_dest_banner_unknown_no_send() -> R<()> {
    let cx = setup()?;
    let ask = raise_group_ask(&cx)?;
    let seq0 = seq_now(&cx)?;
    let guard = DestGuard::remove_class(cx.iq, DIPEN_ADMIN)?;
    let removed: Vec<String> = guard.removed().iter().map(|r| r.jid.clone()).collect();
    if !jids_of(&dest(&cx)?, DIPEN_ADMIN).is_empty() {
        return fail("dipen_admin dest_jid still present after removal");
    }

    let e = escalate_ok(&cx.iq, ask, &key("tap"))?;
    one_banner(&cx, ask)?;
    wait_for(&format!("escalate row {} UNKNOWN via handoff", e.outbox_id), WAIT_POLLS, || {
        let r = rows(&cx, ask)?;
        Ok((r.len() == 1 && r[0].state == "UNKNOWN").then_some(()))
    })?;
    hold_steady(|| {
        let r = rows(&cx, ask)?;
        if r.len() != 1 || r[0].state != "UNKNOWN" {
            return fail(format!("empty-dest row must stay UNKNOWN (one row): {r:?}"));
        }
        no_sends_to(&cx, &removed, seq0, "empty dest")
    })?;
    one_banner(&cx, ask)?;
    guard.restore()
}

// ---------------------------------------------------------------------
// 6.7 Faults (G7-2, table §2 last two rows)
// ---------------------------------------------------------------------

/// G7-2: escalate at 3001 (no sync standby at BEGIN) writes nothing; the
/// same-key retry after recovery is 200 and inserts the banner.
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn fault_3001_escalate_at_begin() -> R<()> {
    let cx = setup()?;
    let ask = raise_group_ask(&cx)?;
    let k = key("esc3001");

    let standby = ServiceGuard::stop(STANDBY)?;
    let r = cx.slow().escalate(ask, &k)?;
    standby.restore()?;
    r.expect(503, Some(3001))?;

    if !cx.iq.banners_for(ask)?.is_empty() || !rows(&cx, ask)?.is_empty() || escalate_events(&cx, ask)? != 0 {
        return fail(format!("3001 at BEGIN must leave 0 writes (banner, outbox, FR-2) for ask {ask}"));
    }
    let e = escalate_ok(&cx.slow(), ask, &k)?;
    one_banner(&cx, ask)?;
    let r = rows(&cx, ask)?;
    if r.len() != 1 || r[0].id != e.outbox_id {
        return fail(format!("retry after 3001 must give 1 outbox row {}: {r:?}", e.outbox_id));
    }
    Ok(())
}

/// G7-2: escalate at 3006 (COMMIT not confirmed); the same-key retry
/// returns the first result: 1 banner, 1 outbox row.
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn fault_3006_escalate_on_commit() -> R<()> {
    let cx = setup()?;
    let ask = raise_group_ask(&cx)?;
    let k = key("esc3006");

    let standby = ServiceGuard::pause(STANDBY)?;
    let r = cx.slow().escalate(ask, &k)?;
    standby.restore()?;
    r.expect(503, Some(3006))?;

    let e = escalate_ok(&cx.slow(), ask, &k)?;
    let e2 = escalate_ok(&cx.iq, ask, &key("esc3006b"))?;
    if e2 != e {
        return fail(format!("after 3006 every tap must return the first result {e:?}, got {e2:?}"));
    }
    one_banner(&cx, ask)?;
    let r = rows(&cx, ask)?;
    if r.len() != 1 || r[0].id != e.outbox_id {
        return fail(format!("after 3006 retry: expected 1 outbox row {}, got {r:?}", e.outbox_id));
    }
    let n = escalate_events(&cx, ask)?;
    if n != 1 {
        return fail(format!("after 3006 retry: expected 1 FR-2 escalate record, got {n}"));
    }
    Ok(())
}

/// G7-2: confirm at 3001 leaves both invoices unchanged (0 CAS, 0
/// adjust); the same-key retry gives one supersede and one adjust.
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn fault_3001_confirm_at_begin() -> R<()> {
    let cx = setup()?;
    let (p, _) = s111_pair(&cx, false)?;
    let token = prompt(&cx, &p)?;
    let v0 = versions(&cx, &p)?;
    let k = key("conf3001");

    let standby = ServiceGuard::stop(STANDBY)?;
    let r = cx.slow().confirm(p.old, p.new, &token, v0, &k)?;
    standby.restore()?;
    r.expect(503, Some(3001))?;
    untouched(&cx, &p, v0, "confirm at 3001")?;

    let first = confirmed(cx.slow().confirm(p.old, p.new, &token, v0, &k)?)?;
    one_supersede_one_adjust(&cx, &p)?;
    let again = confirmed(cx.iq.confirm(p.old, p.new, &token, v0, &k)?)?;
    if again != first {
        return fail(format!("same-key repeat must return the first result {first:?}, got {again:?}"));
    }
    one_supersede_one_adjust(&cx, &p)
}

/// G7-2: confirm at 3006; the same-key retry returns the first result:
/// one supersede, one adjust.
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn fault_3006_confirm_on_commit() -> R<()> {
    let cx = setup()?;
    let (p, _) = s111_pair(&cx, false)?;
    let token = prompt(&cx, &p)?;
    let v0 = versions(&cx, &p)?;
    let k = key("conf3006");

    let standby = ServiceGuard::pause(STANDBY)?;
    let r = cx.slow().confirm(p.old, p.new, &token, v0, &k)?;
    standby.restore()?;
    r.expect(503, Some(3006))?;

    let first = confirmed(cx.slow().confirm(p.old, p.new, &token, v0, &k)?)?;
    one_supersede_one_adjust(&cx, &p)?;
    let again = confirmed(cx.iq.confirm(p.old, p.new, &token, v0, &k)?)?;
    if again != first {
        return fail(format!("same-key repeat must return the first result {first:?}, got {again:?}"));
    }
    one_supersede_one_adjust(&cx, &p)
}

// ---------------------------------------------------------------------
// 6.8 Lease expiry then late ack (G7-2)
// ---------------------------------------------------------------------

/// G7-2: acting as the bridge, claim the escalate row and let the 10 s
/// lease (DB `clock_timestamp()`) expire to UNKNOWN; the late `/ack` makes
/// it DONE; with the real bridge back, 0 sends to Dipen (no second msg).
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn lease_expiry_then_late_ack_done_no_send() -> R<()> {
    let cx = setup()?;
    let dipen = dipen_jids(&cx)?;
    let ask = raise_group_ask(&cx)?;
    let seq0 = seq_now(&cx)?;
    let bridge = ServiceGuard::stop(BRIDGE)?;
    let br = cx.bridge()?;

    let e = escalate_ok(&cx.iq, ask, &key("tap"))?;
    let p = claim(&cx, &br, ask)?;
    if p.id != e.outbox_id {
        return fail(format!("claimed row {} is not the escalate row {}", p.id, e.outbox_id));
    }
    let st = row_state(&cx, ask, p.id)?;
    if st != "CLAIMED" {
        return fail(format!("pulled row must be CLAIMED, is {st}"));
    }
    wait_for("lease expiry -> UNKNOWN", LONG_POLLS, || {
        let r = rows(&cx, ask)?;
        never_new_or_dead(&r)?;
        Ok((row_state(&cx, ask, p.id)? == "UNKNOWN").then_some(()))
    })?;

    br.ack(p.id, p.lease_token.as_deref())?.ok()?;
    wait_for("late ack -> DONE", WAIT_POLLS, || Ok((row_state(&cx, ask, p.id)? == "DONE").then_some(())))?;
    let snap = rows(&cx, ask)?;
    if snap.len() != 1 {
        return fail(format!("expected the one escalate row only, got {snap:?}"));
    }

    bridge.restore()?;
    hold_steady(|| {
        let now = rows(&cx, ask)?;
        if now != snap {
            return fail(format!("rows moved after late ack: {snap:?} -> {now:?}"));
        }
        no_sends_to(&cx, &dipen, seq0, "late ack must not send a second Dipen msg")
    })?;
    one_banner(&cx, ask)
}

// ---------------------------------------------------------------------
// 6.9 No clerk resend (R3-3)
// ---------------------------------------------------------------------

/// R3-3 / FR-151: three seeded-class pre-send fails -> HELD; no resend
/// route works, a re-tap returns the first result, nothing moves, 0 sends.
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn no_clerk_resend_from_held() -> R<()> {
    let cx = setup()?;
    let dipen = dipen_jids(&cx)?;
    let ask = raise_group_ask(&cx)?;
    let seq0 = seq_now(&cx)?;
    let bridge = ServiceGuard::stop(BRIDGE)?;
    let br = cx.bridge()?;

    let e = escalate_ok(&cx.iq, ask, &key("tap"))?;
    for i in 1..=3 {
        let p = claim(&cx, &br, ask)?;
        br.fail(p.id, p.attempt_no)?
            .ok()
            .map_err(|err| E2eError(format!("fail #{i}: {err}")))?;
    }
    wait_for("HELD after 3 pre-send fails", WAIT_POLLS, || {
        let r = rows(&cx, ask)?;
        never_new_or_dead(&r)?;
        Ok((r.iter().any(|x| x.state == "HELD") && !r.iter().any(|x| x.state == "CLAIMED")).then_some(()))
    })?;
    assert_no_clerk_resend(&cx, ask, &e, "HELD", bridge, &dipen, seq0)
}

/// R3-3 / FR-151: UNKNOWN (bridge `/unknown`); no resend route works, a
/// re-tap returns the first result, nothing moves, 0 sends.
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn no_clerk_resend_from_unknown() -> R<()> {
    let cx = setup()?;
    let dipen = dipen_jids(&cx)?;
    let ask = raise_group_ask(&cx)?;
    let seq0 = seq_now(&cx)?;
    let bridge = ServiceGuard::stop(BRIDGE)?;
    let br = cx.bridge()?;

    let e = escalate_ok(&cx.iq, ask, &key("tap"))?;
    let p = claim(&cx, &br, ask)?;
    br.unknown(p.id, p.attempt_no)?.ok()?;
    wait_for("UNKNOWN after /unknown", WAIT_POLLS, || {
        Ok((row_state(&cx, ask, p.id)? == "UNKNOWN").then_some(()))
    })?;
    assert_no_clerk_resend(&cx, ask, &e, "UNKNOWN", bridge, &dipen, seq0)
}

// ---------------------------------------------------------------------
// Helper unit tests (no stack; always run)
// ---------------------------------------------------------------------

fn parse(s: &str) -> Value {
    crate::outbound::json::parse(s.as_bytes()).unwrap()
}

#[test]
fn obj_builds_object_last_key_wins() {
    let v = api::obj(vec![("b", 1i64.into()), ("a", "x".into()), ("b", 2i64.into())]);
    assert_eq!(v.to_string(), r#"{"a":"x","b":2}"#);
}

#[test]
fn bodies_follow_v048_api_shapes() {
    assert_eq!(
        api::ingest_body(3, "T/82", 7, 9, NET_82_PAISE).to_string(),
        r#"{"booking_id":9,"invoice_no":"T/82","issuer_id":3,"party_id":7,"payload":{"invoice_no":"T/82","net_rate_paise":"15345200","source":"holdout-e2e U3.29"}}"#
    );
    assert_eq!(
        api::confirm_body(1, 2, "tok", 3, 1).to_string(),
        r#"{"actor":"holdout-e2e/u329-device","bind_token":"tok","expected_versions":{"new":1,"old":3},"new_invoice_id":2,"old_invoice_id":1}"#
    );
    assert_eq!(api::prompt_body(5).to_string(), r#"{"old_invoice_id":5}"#);
    assert_eq!(api::escalate_body().to_string(), r#"{"actor":"holdout-e2e/u329-device"}"#);
    assert_eq!(
        api::dest_jid_body("", 4).to_string(),
        r#"{"actor":"holdout-e2e/u329-device","class":"","expected_version":4}"#
    );
    assert_eq!(
        api::fail_body(2).to_string(),
        r#"{"attempt_no":2,"class":"local_log","definitive":true,"reason":"holdout-e2e pre-send failure"}"#
    );
    assert_eq!(
        api::unknown_body(1).to_string(),
        r#"{"attempt_no":1,"phase":"ATTEMPTING","reason":"holdout-e2e send outcome unknown"}"#
    );
    let ack = api::ack_body("G1", "2026-11-30T05:00:00Z", Some("L"));
    for k in ["gowa_msg_id", "sent_at", "t0", "t1", "t7", "lease_token"] {
        assert!(ack.get(k).is_some(), "ack body missing {k}");
    }
    assert!(api::ack_body("G1", "x", None).get("lease_token").is_none());
}

#[test]
fn problem_code_and_reply_expect() {
    let body = parse(r#"{"type":"urn:toolaah:err:HELD","status":503,"code":"HELD","code_num":3006}"#);
    assert_eq!(api::problem_code(&body), Some(3006));
    let r = Reply { what: "x".into(), status: 503, body: body.clone() };
    assert!(r.clone().expect(503, Some(3006)).is_ok());
    assert!(r.clone().expect(503, Some(3001)).is_err());
    assert!(r.clone().ok().is_err());
    assert_eq!(api::problem_code(&parse(r#"{"code_num":"2023"}"#)), Some(2023));
    assert_eq!(api::problem_code(&parse("{}")), None);
}

#[test]
fn parse_escalated_needs_all_fields() {
    let ok = parse(r#"{"ask":"ESCALATED","banner_id":4,"outbox_id":"9"}"#);
    assert_eq!(parse_escalated(&ok).unwrap(), Escalated { banner_id: 4, outbox_id: 9 });
    assert!(parse_escalated(&parse(r#"{"ask":"OPEN","banner_id":4,"outbox_id":9}"#)).is_err());
    assert!(parse_escalated(&parse(r#"{"ask":"ESCALATED","outbox_id":9}"#)).is_err());
    assert!(parse_escalated(&parse(r#"{"ask":"ESCALATED","banner_id":4}"#)).is_err());
}

fn send(seq: i64, phone: &str) -> Send {
    Send { seq, kind: "message".into(), phone: phone.into(), message: None, message_id: format!("m{seq}") }
}

#[test]
fn dipen_admin_filter_counts_only_admin_jids() {
    let dest = api::parse_dest_jids(&parse(
        r#"{"items":[{"jid":"919800000001@s.whatsapp.net","class":"dipen_admin","allowlist_version":1},
                     {"jid":"120363000000000001@g.us","class":"lks_group","allowlist_version":3}]}"#,
    ))
    .unwrap();
    let sends = vec![
        send(1, "120363000000000001@g.us"),
        send(2, "+91 98000 00001"),
        send(3, "919800000002@s.whatsapp.net"),
        send(4, "919800000001"),
    ];
    let hits: Vec<i64> = api::dipen_admin_sends(&sends, &dest).iter().map(|s| s.seq).collect();
    assert_eq!(hits, vec![2, 4]);
    assert_eq!(jids_of(&dest, LKS_GROUP), vec!["120363000000000001@g.us".to_string()]);
    assert!(sends_to_jids(&sends, &[String::new()]).is_empty(), "empty JID must match nothing");
    assert_eq!(max_seq(&sends), 4);
    assert_eq!(max_seq(&[]), 0);
    assert!(api::parse_dest_jids(&parse(r#"[{"jid":"x","class":"lks_group"}]"#)).is_err());
}

#[test]
fn find_ask_matches_message_id_fields() {
    let items = parse(
        r#"[{"id":1,"msg_id":"A"},{"ask_id":7,"source_msg_id":"B"},{"id":9,"wa_msg_id":"C"},{"id":5}]"#,
    );
    let items = items.as_array().unwrap();
    assert_eq!(api::find_ask_for_msg(items, "A"), Some(1));
    assert_eq!(api::find_ask_for_msg(items, "B"), Some(7));
    assert_eq!(api::find_ask_for_msg(items, "C"), Some(9));
    assert_eq!(api::find_ask_for_msg(items, "Z"), None);
}

#[test]
fn money_fields_keep_amounts_only() {
    let v = parse(
        r#"{"id":1,"status":"ISSUED","version":2,"amount_rupee":35455,"qty":{"value":"350000","unit_code":"kg"},
            "payload":{"net_rate_paise":"15345200","source":"x"},"adjusted_in_invoice_id":null}"#,
    );
    let m = money_fields(&v);
    let keys: Vec<&str> = m.keys().map(String::as_str).collect();
    assert_eq!(keys, vec!["amount_rupee", "payload.net_rate_paise", "qty"]);
    let mut changed = v.clone();
    changed.as_object_mut().unwrap().insert("status".into(), "ADJUSTED".into());
    assert_eq!(money_fields(&changed), m, "status is not money");
    changed.as_object_mut().unwrap().insert("amount_rupee".into(), 1i64.into());
    assert_ne!(money_fields(&changed), m);
}

#[test]
fn qe_rows_and_pull_items_parse() {
    let r = api::parse_qe_rows(&parse(
        r#"{"items":[{"id":3,"kind":"query_escalate","state":"UNKNOWN","ask_id":8},
                     {"id":4,"kind":"reply","state":"DONE"},{"id":5,"state":"HELD"}]}"#,
    ))
    .unwrap();
    assert_eq!(
        r,
        vec![
            QeRow { id: 3, state: "UNKNOWN".into(), ask_id: Some(8) },
            QeRow { id: 5, state: "HELD".into(), ask_id: None },
        ]
    );
    assert!(api::parse_qe_rows(&parse(r#"[{"id":3}]"#)).is_err(), "state is required");
    let p = api::parse_pulled(&parse(
        r#"{"items":[{"id":3,"kind":"query_escalate","attempt_no":2,"claim_key":"K","ask_id":8},{"id":4}],"next_cursor":null}"#,
    ))
    .unwrap();
    assert_eq!(p[0], Pulled { id: 3, kind: "query_escalate".into(), attempt_no: 2, lease_token: Some("K".into()), ask_id: Some(8) });
    assert_eq!(p[1].attempt_no, 1);
}

#[test]
fn row_guards_and_events() {
    let ok = [QeRow { id: 1, state: "UNKNOWN".into(), ask_id: None }];
    assert!(never_new_or_dead(&ok).is_ok());
    for bad in ["NEW", "DEAD"] {
        assert!(never_new_or_dead(&[QeRow { id: 1, state: bad.into(), ask_id: None }]).is_err());
    }
    assert!(is_escalate_event(&parse(r#"{"action":"ask.ESCALATED"}"#)));
    assert!(is_escalate_event(&parse(r#"{"type":"query_escalate"}"#)));
    assert!(!is_escalate_event(&parse(r#"{"action":"ask.answered"}"#)));
}

#[test]
fn prompt_text_names_the_pair() {
    assert!(prompt_names_pair("Inv T/83 replaces T/82?", "T/83", "T/82"));
    assert!(!prompt_names_pair("Inv T/82 replaces T/83?", "T/83", "T/82"));
    assert!(!prompt_names_pair("Inv T/83 replaces T/82", "T/83", "T/82"));
}

#[test]
fn compose_args_target_the_test_stack() {
    let a = faults::compose_args("pause", STANDBY);
    assert_eq!(a[0], "compose");
    assert_eq!(a[1], "-f");
    assert!(a[2].ends_with("compose.test.yml"), "{}", a[2]);
    assert_eq!(&a[3..], ["pause", "toolaah-postgres-standby"]);
    assert!(api::core_token_path().to_string_lossy().contains("core_token"));
}
