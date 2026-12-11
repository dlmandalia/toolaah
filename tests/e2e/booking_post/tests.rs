//! U3.27 rows (`04-lld/08-delta-v042-layout.md`): FR-142..149, G7 cond 2
//! (faults) and G7-11 (S111 + thumbs-up after post).
//!
//! Sends are counted on the fake WA bridge only, filtered to the LKS chat
//! of the booking and to stub records after the test's own baseline `seq`.
//! Entries (trades) and row fields are read from the DB (SELECT only). A
//! "0 sends" / "0 entries" claim is checked only after the row is seen in
//! its target state, and then over a settle window.
//!
//! Where a row needs pre-send failures, a lease to run out or a specific
//! ack timing, the test stops `toolaah-wa-bridge` and calls the bridge->core
//! routes itself (api §1); a drop guard always restarts the bridge. Crash
//! and thumbs-up rows use the real bridge.
//!
//! Stack tests need the compose stack and are `#[ignore]`d under a plain
//! `cargo test`. Run them with the stack up:
//! `docker compose -f compose.test.yml up -d --wait` then
//! `cargo test -p toolaah-e2e booking_post:: -- --ignored`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::thread;
use std::time::{Duration, UNIX_EPOCH};

use super::api::{
    self, AckResult, Bridge, PullItem, Reply, StubLog, StubRecord, Ui, booking_post_id_of, new_key,
    parse_ack,
};
use super::db::{self, Bp};
use super::ops::{self, Restore};
use crate::outbound::StackLock;
use crate::outbound::api::{ACTOR, Core, E2eError, R, Role, Stub, digits, fail, random_u64};
use crate::outbound::json::Value;
use crate::stack::{RetryPolicy, SERVICES, wait_healthy};

const POLL: Duration = Duration::from_millis(100);
/// Something that must happen (a state, a send).
const WAIT: Duration = Duration::from_secs(20);
/// Lease expiry: 10 s lease + <= 1 s sweeper + margin (budgets §1).
const LEASE_WAIT: Duration = Duration::from_secs(30);
/// Something that must not happen.
const SETTLE: Duration = Duration::from_secs(4);
const TIMEOUT: Duration = Duration::from_secs(5);
/// Calls that wait on a paused sync standby until core answers 3006.
const FAULT_TIMEOUT: Duration = Duration::from_secs(60);
/// Same-key retry after a fault clears.
const RETRY_FOR: Duration = Duration::from_secs(90);
/// confirm -> HELD_UNPOSTED p99 bound (budgets §1, L10).
const HELD_P99: Duration = Duration::from_secs(10);
const P99_SAMPLES: usize = 100;

const BRIDGE: &str = "toolaah-wa-bridge";
const CORE: &str = "toolaah-core";
const STUB: &str = "toolaah-gowa-stub";
const STANDBY: &str = "toolaah-postgres-standby";

const THUMBS_UP: &str = "\u{1F44D}";
/// The only seeded pre-send class until G5 (api §1, O4).
const PRESEND: &str = "local_log";
/// A WA S111 booking in the LKS group (FR-142 confirm through WA).
const S111_WA_TEXT: &str = "S111 SUSHWANI SILVER 955 KG 32 PETI BUY MCX 153752 PREMIUM -300";
const CLERK_JID: &str = "919800000111@s.whatsapp.net";

struct Ctx {
    _lock: StackLock,
    core: Core,
    ui: Ui,
    bridge: Bridge,
    stub: Stub,
    log: StubLog,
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
    let core_addr = addr(CORE)?;
    let stub_addr = addr(STUB)?;
    Ok(Ctx {
        _lock: lock,
        core: Core {
            addr: core_addr,
            timeout: TIMEOUT,
        },
        ui: Ui {
            addr: core_addr,
            timeout: TIMEOUT,
        },
        bridge: Bridge {
            addr: core_addr,
            timeout: TIMEOUT,
            token: api::bridge_token()?,
        },
        stub: Stub {
            addr: stub_addr,
            timeout: TIMEOUT,
        },
        log: StubLog {
            addr: stub_addr,
            timeout: TIMEOUT,
        },
    })
}

fn ensure(cond: bool, msg: impl FnOnce() -> String) -> R<()> {
    if cond { Ok(()) } else { fail(msg()) }
}

/// Polls `f` until it yields `Some`, for up to `limit`.
fn wait_for<T>(what: &str, limit: Duration, mut f: impl FnMut() -> R<Option<T>>) -> R<T> {
    let start = ops::stopwatch();
    let mut last_err = None;
    loop {
        match f() {
            Ok(Some(v)) => return Ok(v),
            Ok(None) => {}
            Err(e) => last_err = Some(e),
        }
        if start.elapsed() >= limit {
            return fail(format!(
                "timed out after {limit:?} waiting for {what}{}",
                last_err
                    .map(|e| format!(" (last error: {e})"))
                    .unwrap_or_default()
            ));
        }
        thread::sleep(POLL);
    }
}

/// Like [`wait_for`], but the first `Err` fails at once: for waits whose
/// `Err` is a verdict (a thumbs-up before the post, two booking_posts for
/// one confirm), not a transient read error.
fn wait_strict<T>(what: &str, limit: Duration, mut f: impl FnMut() -> R<Option<T>>) -> R<T> {
    let start = ops::stopwatch();
    loop {
        if let Some(v) = f()? {
            return Ok(v);
        }
        if start.elapsed() >= limit {
            return fail(format!("timed out after {limit:?} waiting for {what}"));
        }
        thread::sleep(POLL);
    }
}

/// Checks `f` over the whole settle window; the first `Err` fails.
fn hold_steady(mut f: impl FnMut() -> R<()>) -> R<()> {
    let start = ops::stopwatch();
    while start.elapsed() < SETTLE {
        f()?;
        thread::sleep(POLL);
    }
    f()
}

fn wait_bp(id: i64, what: &str, limit: Duration, pred: impl Fn(&Bp) -> bool) -> R<Bp> {
    let mut last = None;
    let r = wait_for(&format!("booking_post {id} {what}"), limit, || {
        let row = db::bp(id)?;
        let hit = pred(&row);
        last = Some(row.clone());
        Ok(hit.then_some(row))
    });
    r.map_err(|e| E2eError(format!("{e}; last row: {last:?}")))
}

fn wait_state(id: i64, state: &str, limit: Duration) -> R<Bp> {
    wait_bp(id, &format!("in {state}"), limit, |b| b.state == state)
}

/// Exactly one entry: POSTED, one trade, an ack kind and time, no live
/// outbox row (FR-143, FR-146, P1).
fn one_entry(b: &Bp, why: &str) -> R<()> {
    ensure(
        b.state == "POSTED"
            && b.trades == 1
            && b.ack_kind.is_some()
            && b.ack_at_us.is_some()
            && b.posted_at_us.is_some()
            && b.live_outbox == 0,
        || format!("{why}: expected POSTED with exactly 1 entry, got {b:?}"),
    )
}

/// No entry: no trade, never posted, no ack recorded (FR-143).
fn no_entry(b: &Bp, why: &str) -> R<()> {
    ensure(
        b.trades == 0 && b.posted_at_us.is_none() && b.ack_kind.is_none() && b.state != "POSTED",
        || format!("{why}: expected 0 entries and no ack, got {b:?}"),
    )
}

/// Calls `f` with the same key until the reply is not 503 3001/3004/3006
/// (and not a transport error, e.g. while core restarts). Returns the
/// final reply and every retryable code seen.
fn retry_same_key(
    what: &str,
    limit: Duration,
    mut f: impl FnMut() -> R<Reply>,
) -> R<(Reply, Vec<i64>)> {
    let start = ops::stopwatch();
    let mut seen = Vec::new();
    loop {
        match f() {
            Ok(r) if r.is_retryable() => seen.extend(r.code),
            Ok(r) => return Ok((r, seen)),
            Err(e) if start.elapsed() >= limit => {
                return fail(format!("{what}: still failing after {limit:?}: {e}"));
            }
            Err(_) => {}
        }
        if start.elapsed() >= limit {
            return fail(format!(
                "{what}: still 503 after {limit:?} (codes seen {seen:?})"
            ));
        }
        thread::sleep(Duration::from_millis(250));
    }
}

#[derive(Debug, Clone)]
struct Booking {
    bp: i64,
}

/// A new client party and its S111 confirm; returns the booking_post.
fn confirm(cx: &Ctx) -> R<Booking> {
    let party = cx.core.create_party(Role::Client)?;
    let since = db::now_us()?;
    let key = new_key("confirm");
    let body = cx.ui.confirm_s111(party, &key)?.ok("S111 confirm")?;
    let bp = match booking_post_id_of(&body) {
        Some(id) => id,
        None => wait_strict("one new booking_post after the confirm", WAIT, || {
            let ids = db::bp_ids_since(since)?;
            match ids.as_slice() {
                [] => Ok(None),
                [id] => Ok(Some(*id)),
                _ => fail(format!(
                    "one confirm made {} booking_posts: {ids:?}",
                    ids.len()
                )),
            }
        })?,
    };
    Ok(Booking { bp })
}

#[derive(Debug, Clone, Copy)]
struct Claim {
    outbox: i64,
    attempt_no: i64,
}

/// Pulls as the bridge until the newest `NEW` outbox row of `bp` is handed
/// off; checks the pull carries a lease of at most 10 s (R2-4).
fn claim(cx: &Ctx, bp: i64) -> R<Claim> {
    let (item, attempt_no): (PullItem, i64) = wait_for(
        &format!("a pull to hand off booking_post {bp}"),
        WAIT,
        || {
            let rows = db::outbox_rows(bp)?;
            let Some(target) = rows
                .iter()
                .filter(|r| r.state == "NEW")
                .max_by_key(|r| r.attempt_no)
            else {
                return Ok(None);
            };
            Ok(cx
                .bridge
                .pull(1000)?
                .into_iter()
                .find(|it| it.id == target.id)
                .map(|it| (it, target.attempt_no)))
        },
    )?;
    ensure(item.kind == "booking_post", || {
        format!(
            "pull item {} has kind {:?}, expected booking_post",
            item.id, item.kind
        )
    })?;
    let lease = item.lease_remaining_ms.ok_or_else(|| {
        E2eError(format!(
            "pull item {} has no lease_remaining_ms (R2-4)",
            item.id
        ))
    })?;
    ensure(lease > 0 && lease <= 10_000, || {
        format!(
            "pull item {}: lease_remaining_ms {lease} not in (0, 10000]",
            item.id
        )
    })?;
    if let Some(b) = item.booking_post_id {
        ensure(b == bp, || {
            format!(
                "pull item {} names booking_post {b}, expected {bp}",
                item.id
            )
        })?;
    }
    Ok(Claim {
        outbox: item.id,
        attempt_no,
    })
}

fn now_rfc3339() -> String {
    ops::rfc3339_utc(ops::host_now())
}

fn device_ack_body() -> Value {
    let t = now_rfc3339();
    api::ack_body(&format!("HO-GOWA-{:016X}", random_u64()), &t, &t, &t, &t)
}

/// A definitive pre-send `/fail` of class `local_log`, retried with the
/// same key on 3001/3004/3006 (api §1); must end 200.
fn fail_ok(cx: &Ctx, c: Claim) -> R<()> {
    let key = new_key("fail");
    let body = api::fail_body(
        "holdout: send_log fsync failed",
        PRESEND,
        true,
        c.attempt_no,
    );
    let (r, _) = retry_same_key("/fail", WAIT, || cx.bridge.fail_send(c.outbox, &key, &body))?;
    r.ok(&format!(
        "/fail outbox {} attempt {}",
        c.outbox, c.attempt_no
    ))
    .map(|_| ())
}

fn ack(cx: &Ctx, outbox: i64, key: &str, body: &Value) -> R<Reply> {
    Ok(retry_same_key("/ack", WAIT, || cx.bridge.ack(outbox, key, body))?.0)
}

fn ack_posted(cx: &Ctx, outbox: i64, key: &str, body: &Value) -> R<(Reply, AckResult)> {
    let r = ack(cx, outbox, key, body)?;
    let v = r.clone().ok(&format!("/ack outbox {outbox}"))?;
    let a = parse_ack(&v)?;
    ensure(a.posted, || {
        format!("/ack outbox {outbox} did not post: {v}")
    })?;
    Ok((r, a))
}

/// Three definitive pre-send fails -> HELD_UNPOSTED (FR-144).
fn to_held(cx: &Ctx, bp: i64) -> R<Bp> {
    for n in 1..=3 {
        let c = claim(cx, bp)?;
        ensure(c.attempt_no == n, || {
            format!(
                "booking_post {bp}: attempt {n} was handed off as attempt_no {}",
                c.attempt_no
            )
        })?;
        fail_ok(cx, c)?;
    }
    wait_state(bp, "HELD_UNPOSTED", WAIT)
}

/// Handoff, then the bridge reports `/unknown` (restart, last phase
/// ATTEMPTING) -> SEND_UNKNOWN (FR-147).
fn to_unknown(cx: &Ctx, bp: i64) -> R<Bp> {
    let c = claim(cx, bp)?;
    let key = new_key("unknown");
    let body = api::unknown_body("holdout: restart found ATTEMPTING", c.attempt_no);
    let (r, _) = retry_same_key("/unknown", WAIT, || {
        cx.bridge.unknown(c.outbox, &key, &body)
    })?;
    r.ok(&format!("/unknown outbox {}", c.outbox))?;
    wait_state(bp, "SEND_UNKNOWN", WAIT)
}

/// Group messages (stub kind `message`) to `chat_jid` after `after_seq`.
fn group_msgs(cx: &Ctx, chat_jid: &str, after_seq: i64) -> R<Vec<i64>> {
    let want = digits(chat_jid);
    ensure(!want.is_empty(), || {
        format!("booking chat_jid {chat_jid:?} has no digits")
    })?;
    Ok(cx
        .stub
        .sends()?
        .into_iter()
        .filter(|s| s.seq > after_seq && s.kind == "message" && digits(&s.phone) == want)
        .map(|s| s.seq)
        .collect())
}

fn stop_bridge() -> R<Restore> {
    Restore::stop(BRIDGE)
}

// ---------------------------------------------------------------------
// 1. FR-142, G7-11: S111 reaches POSTED with ack_at < posted_at; one
//    group post on the fake bridge.
// ---------------------------------------------------------------------
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn s111_ack_before_post() -> R<()> {
    let cx = setup()?;
    let base = cx.log.max_seq()?;
    let b = confirm(&cx)?;
    let row = wait_state(b.bp, "POSTED", LEASE_WAIT)?;
    one_entry(&row, "S111 after a device ack")?;
    ensure(row.ack_kind.as_deref() == Some("device"), || {
        format!(
            "S111 posted by the real bridge: ack_kind {:?}, expected device",
            row.ack_kind
        )
    })?;
    let (ack_at, posted_at) = (row.ack_at_us, row.posted_at_us);
    ensure(
        matches!((ack_at, posted_at), (Some(a), Some(p)) if a < p),
        || format!("FR-142: ack_at {ack_at:?} must be earlier than posted_at {posted_at:?}"),
    )?;
    hold_steady(|| {
        let msgs = group_msgs(&cx, &row.chat_jid, base)?;
        ensure(msgs.len() == 1, || {
            format!("S111: expected exactly 1 group post on the fake bridge, got {msgs:?}")
        })?;
        one_entry(&db::bp(b.bp)?, "S111 settle")
    })
}

// ---------------------------------------------------------------------
// 2. FR-143: no device or clerk ack = 0 entries, in SENDING,
//    SEND_UNKNOWN and HELD_UNPOSTED.
// ---------------------------------------------------------------------
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn no_entry_without_ack() -> R<()> {
    let cx = setup()?;
    let _bridge = stop_bridge()?;

    let b1 = confirm(&cx)?;
    let row = wait_state(b1.bp, "SENDING", WAIT)?;
    no_entry(&row, "SENDING after confirm")?;
    hold_steady(|| {
        let r = db::bp(b1.bp)?;
        ensure(r.state == "SENDING", || {
            format!("left SENDING without the bridge: {r:?}")
        })?;
        no_entry(&r, "SENDING, no ack")
    })?;

    to_unknown(&cx, b1.bp)?;
    hold_steady(|| {
        let r = db::bp(b1.bp)?;
        ensure(r.state == "SEND_UNKNOWN", || {
            format!("left SEND_UNKNOWN: {r:?}")
        })?;
        no_entry(&r, "SEND_UNKNOWN, no ack")
    })?;

    let b2 = confirm(&cx)?;
    to_held(&cx, b2.bp)?;
    hold_steady(|| {
        let r = db::bp(b2.bp)?;
        ensure(r.state == "HELD_UNPOSTED", || {
            format!("left HELD_UNPOSTED: {r:?}")
        })?;
        no_entry(&r, "HELD_UNPOSTED, no ack")
    })
}

// ---------------------------------------------------------------------
// 3. FR-145: fail, fail, ack = POSTED once, auto_attempts 2. A non
//    pre-send class or a non-definitive fail is 400 2018 and counts nothing.
// ---------------------------------------------------------------------
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn fail_fail_ack_posts_once() -> R<()> {
    let cx = setup()?;
    let _bridge = stop_bridge()?;
    let b = confirm(&cx)?;

    let c1 = claim(&cx, b.bp)?;
    ensure(c1.attempt_no == 1, || {
        format!("first handoff is attempt {}", c1.attempt_no)
    })?;
    for (class, definitive) in [("gowa_4xx", true), (PRESEND, false)] {
        let body = api::fail_body("holdout: not a pre-send fail", class, definitive, 1);
        cx.bridge
            .fail_send(c1.outbox, &new_key("fail2018"), &body)?
            .expect(
                400,
                2018,
                &format!("/fail class {class} definitive {definitive}"),
            )?;
    }
    let r = db::bp(b.bp)?;
    ensure(
        r.state == "SENDING" && r.auto_attempts == 0 && r.attempt_seq == 1,
        || format!("a 2018 /fail changed the row: {r:?}"),
    )?;

    fail_ok(&cx, c1)?;
    let c2 = claim(&cx, b.bp)?;
    ensure(c2.attempt_no == 2, || {
        format!("second handoff is attempt {}", c2.attempt_no)
    })?;
    fail_ok(&cx, c2)?;
    let c3 = claim(&cx, b.bp)?;
    ensure(c3.attempt_no == 3, || {
        format!("third handoff is attempt {}", c3.attempt_no)
    })?;
    let (_, a) = ack_posted(&cx, c3.outbox, &new_key("ack"), &device_ack_body())?;
    if let Some(id) = a.booking_post_id {
        ensure(id == b.bp, || {
            format!("/ack names booking_post {id}, expected {}", b.bp)
        })?;
    }

    let row = wait_state(b.bp, "POSTED", WAIT)?;
    one_entry(&row, "fail, fail, ack")?;
    ensure(row.auto_attempts == 2 && row.attempt_seq == 3, || {
        format!("fail, fail, ack: expected auto_attempts 2, attempt_seq 3, got {row:?}")
    })?;
    ensure(row.ack_kind.as_deref() == Some("device"), || {
        format!("device ack recorded as {:?}", row.ack_kind)
    })?;

    // A stale /fail for attempt 1 after POSTED: 2014 or NFR-17 200, no change.
    let stale = cx.bridge.fail_send(
        c1.outbox,
        &new_key("stale"),
        &api::fail_body("holdout: stale", PRESEND, true, 1),
    )?;
    ensure(
        stale.is_ok() || (stale.status == 409 && stale.code == Some(2014)),
        || format!("stale /fail after POSTED: expected 200 or 409/2014, got {stale:?}"),
    )?;
    let after = db::bp(b.bp)?;
    one_entry(&after, "after a stale /fail")?;
    ensure(
        after.auto_attempts == 2 && after.version == row.version,
        || format!("stale /fail changed the POSTED row: {row:?} -> {after:?}"),
    )
}

// ---------------------------------------------------------------------
// 4. FR-144, G7 cond 5: 3 fails -> HELD_UNPOSTED + held alert; clerk
//    resend -> SENDING (auto 0, manual 1); ack -> 1 entry.
// ---------------------------------------------------------------------
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn three_fails_hold_then_resend() -> R<()> {
    let cx = setup()?;
    let _bridge = stop_bridge()?;
    let before = cx.ui.alerts()?;
    let b = confirm(&cx)?;

    let held = to_held(&cx, b.bp)?;
    ensure(
        held.auto_attempts == 3
            && held.manual_resends == 0
            && held.attempt_seq == 3
            && held.held_alerts == 1
            && held.live_outbox == 0,
        || {
            format!(
                "after 3 fails: expected auto 3, manual 0, seq 3, 1 held alert, 0 live outbox, got {held:?}"
            )
        },
    )?;
    no_entry(&held, "HELD_UNPOSTED")?;
    let after = cx.ui.alerts()?;
    ensure(after.held > before.held, || {
        format!("held alert count did not rise: {before:?} -> {after:?}")
    })?;
    let listed = cx.ui.held_row("HELD_UNPOSTED", b.bp)?.ok_or_else(|| {
        E2eError(format!(
            "booking_post {} not in the HELD_UNPOSTED list",
            b.bp
        ))
    })?;
    ensure(
        listed.state == "HELD_UNPOSTED"
            && listed.auto_attempts == 3
            && listed.manual_resends == 0
            && listed.actions.iter().any(|a| a == "resend"),
        || format!("held list row: {listed:?}"),
    )?;

    let v = cx
        .ui
        .resend(b.bp, held.version, &new_key("resend"))?
        .ok("clerk resend from HELD_UNPOSTED")?;
    ensure(
        v.get("state").and_then(Value::as_str) == Some("SENDING"),
        || format!("resend reply {v}, expected state SENDING"),
    )?;
    let r = db::bp(b.bp)?;
    ensure(
        r.state == "SENDING"
            && r.auto_attempts == 0
            && r.manual_resends == 1
            && r.attempt_seq == 4
            && r.live_outbox == 1,
        || {
            format!(
                "after resend: expected SENDING, auto 0, manual 1, seq 4, 1 live outbox, got {r:?}"
            )
        },
    )?;

    let c = claim(&cx, b.bp)?;
    ensure(c.attempt_no == 4, || {
        format!("resend handed off as attempt {}", c.attempt_no)
    })?;
    ack_posted(&cx, c.outbox, &new_key("ack"), &device_ack_body())?;
    let row = wait_state(b.bp, "POSTED", WAIT)?;
    one_entry(&row, "resend then ack")?;
    ensure(row.manual_resends == 1 && row.auto_attempts == 0, || {
        format!("counters after post: {row:?}")
    })
}

// ---------------------------------------------------------------------
// 5. FR-146, NFR-17: repeated ack, repeated mark-sent and a resend after
//    POSTED each give the first result: 1 entry, no second group message.
// ---------------------------------------------------------------------
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn repeat_is_one() -> R<()> {
    let cx = setup()?;
    let base = cx.log.max_seq()?;
    let bridge = stop_bridge()?;

    // Repeated device ack.
    let b1 = confirm(&cx)?;
    let c = claim(&cx, b1.bp)?;
    let (key, body) = (new_key("ack"), device_ack_body());
    let (r1, _) = ack_posted(&cx, c.outbox, &key, &body)?;
    let posted = wait_state(b1.bp, "POSTED", WAIT)?;
    one_entry(&posted, "first ack")?;
    let r2 = ack(&cx, c.outbox, &key, &body)?;
    ensure(r2.is_ok() && r2.body == r1.body, || {
        format!("repeated /ack (same key, same body): expected the first result {r1:?}, got {r2:?}")
    })?;
    let r3 = ack(&cx, c.outbox, &new_key("reack"), &device_ack_body())?;
    ensure(r3.status == 200, || {
        format!("re-POST /ack after POSTED (L2): expected NFR-17 200, never 2017, got {r3:?}")
    })?;
    let after = db::bp(b1.bp)?;
    one_entry(&after, "after repeated acks")?;
    ensure(after.version == posted.version, || {
        format!("repeated ack changed the POSTED row: {posted:?} -> {after:?}")
    })?;

    // Resend after POSTED: no-op 200, never a second message.
    let outbox_before = db::outbox_rows(b1.bp)?.len();
    let rr = cx.ui.resend(b1.bp, after.version, &new_key("resend"))?;
    ensure(rr.status == 200, || {
        format!("resend after POSTED: expected NFR-17 200 no-op, got {rr:?}")
    })?;
    let r = db::bp(b1.bp)?;
    one_entry(&r, "after a resend of a POSTED row")?;
    ensure(db::outbox_rows(b1.bp)?.len() == outbox_before, || {
        "resend after POSTED inserted an outbox row".to_string()
    })?;

    // Repeated mark-sent.
    let b2 = confirm(&cx)?;
    let u = to_unknown(&cx, b2.bp)?;
    let mk = new_key("mark");
    let m1 = cx.ui.mark_sent(b2.bp, u.version, Some(true), &mk)?;
    let m1v = m1.clone().ok("mark-sent from SEND_UNKNOWN")?;
    let m2 = cx.ui.mark_sent(b2.bp, u.version, Some(true), &mk)?;
    ensure(m2.is_ok() && m2.body == m1v, || {
        format!("repeated mark-sent (same key): expected the first result {m1v}, got {m2:?}")
    })?;
    let marked = db::bp(b2.bp)?;
    one_entry(&marked, "after repeated mark-sent")?;
    let m3 = cx
        .ui
        .mark_sent(b2.bp, marked.version, Some(true), &new_key("mark2"))?;
    ensure(m3.status == 200 || m3.status == 409, || {
        format!("mark-sent of a POSTED row: expected 200 (NFR-17) or 409, got {m3:?}")
    })?;
    one_entry(&db::bp(b2.bp)?, "after a second mark-sent")?;

    // Real bridge back: no group message for either booking.
    bridge.restore()?;
    hold_steady(|| {
        let msgs = group_msgs(&cx, &r.chat_jid, base)?;
        ensure(msgs.is_empty(), || {
            format!("repeat/resend after POSTED sent group messages: {msgs:?}")
        })?;
        one_entry(&db::bp(b1.bp)?, "b1 settle")?;
        one_entry(&db::bp(b2.bp)?, "b2 settle")
    })
}

// ---------------------------------------------------------------------
// 6. FR-147: real bridge SIGKILLed after ATTEMPTING, before ack ->
//    SEND_UNKNOWN; 0 further sends, 0 auto resends.
// ---------------------------------------------------------------------
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn bridge_crash_send_unknown_no_auto() -> R<()> {
    let cx = setup()?;
    let base = cx.log.max_seq()?;
    // GOWA (the stub) frozen: the bridge logs ATTEMPTING, then blocks.
    let stub = Restore::pause(STUB)?;
    let b = confirm(&cx)?;
    wait_for("the real bridge to claim attempt 1", WAIT, || {
        Ok(db::outbox_rows(b.bp)?
            .iter()
            .any(|r| r.attempt_no == 1 && r.state == "CLAIMED")
            .then_some(()))
    })?;
    thread::sleep(Duration::from_secs(1));
    let killed = Restore::kill(BRIDGE)?;
    stub.restore()?;
    killed.restore()?;

    let row = wait_state(b.bp, "SEND_UNKNOWN", LEASE_WAIT)?;
    no_entry(&row, "SEND_UNKNOWN after the bridge crash")?;
    let n0 = group_msgs(&cx, &row.chat_jid, base)?;
    ensure(n0.len() <= 1, || {
        format!("bridge crash: {} group sends: {n0:?}", n0.len())
    })?;
    hold_steady(|| {
        let r = db::bp(b.bp)?;
        ensure(
            r.state == "SEND_UNKNOWN"
                && r.auto_attempts == 0
                && r.attempt_seq == 1
                && r.live_outbox == 0,
            || format!("SEND_UNKNOWN must not auto-resend (P7): {r:?}"),
        )?;
        no_entry(&r, "SEND_UNKNOWN settle")?;
        let now = group_msgs(&cx, &row.chat_jid, base)?;
        ensure(now == n0, || {
            format!("further sends after the crash: before {n0:?}, now {now:?}")
        })
    })?;
    let outbox = db::outbox_rows(b.bp)?;
    ensure(
        outbox.len() == 1 && outbox.iter().all(|o| o.state == "UNKNOWN"),
        || format!("expected one terminal UNKNOWN outbox row, got {outbox:?}"),
    )
}

// ---------------------------------------------------------------------
// 7a. FR-148, FR-143: mark-sent seen_in_group:true from SEND_UNKNOWN and
//     from HELD_UNPOSTED = POSTED, 1 entry, clerk ack with user and time.
//     A stale version is 409 with 0 writes.
// ---------------------------------------------------------------------
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn clerk_seen_marks_sent() -> R<()> {
    let cx = setup()?;
    let _bridge = stop_bridge()?;

    let b1 = confirm(&cx)?;
    let u = to_unknown(&cx, b1.bp)?;
    let stale = cx
        .ui
        .mark_sent(b1.bp, u.version - 1, Some(true), &new_key("stale"))?;
    ensure(stale.status == 409, || {
        format!("mark-sent with a stale version: {stale:?}")
    })?;
    let still = db::bp(b1.bp)?;
    ensure(
        still.state == "SEND_UNKNOWN" && still.version == u.version,
        || format!("stale mark-sent wrote: {u:?} -> {still:?}"),
    )?;
    no_entry(&still, "after a stale mark-sent")?;

    let b2 = confirm(&cx)?;
    let h = to_held(&cx, b2.bp)?;

    for (bp, version, from) in [
        (b1.bp, u.version, "SEND_UNKNOWN"),
        (b2.bp, h.version, "HELD_UNPOSTED"),
    ] {
        let v = cx
            .ui
            .mark_sent(bp, version, Some(true), &new_key("mark"))?
            .ok(&format!("mark-sent from {from}"))?;
        ensure(
            v.get("state").and_then(Value::as_str) == Some("POSTED"),
            || format!("mark-sent from {from} reply {v}, expected state POSTED"),
        )?;
        let row = db::bp(bp)?;
        one_entry(&row, &format!("mark-sent from {from}"))?;
        ensure(
            row.ack_kind.as_deref() == Some("clerk")
                && row.acked_by.as_deref() == Some(ACTOR)
                && row.seen_in_group == Some(true)
                && row.ack_at_us.is_some(),
            || {
                format!(
                    "FR-148 audit from {from}: expected clerk / {ACTOR} / seen / time, got {row:?}"
                )
            },
        )?;
    }
    hold_steady(|| {
        one_entry(&db::bp(b1.bp)?, "b1 settle")?;
        one_entry(&db::bp(b2.bp)?, "b2 settle")
    })
}

// ---------------------------------------------------------------------
// 7b. FR-149: not seen = resend only. seen_in_group false or absent is
//     400 2016 with 0 writes; resend is offered and works.
// ---------------------------------------------------------------------
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn clerk_not_seen_resend_only() -> R<()> {
    let cx = setup()?;
    let _bridge = stop_bridge()?;
    let b = confirm(&cx)?;
    let u = to_unknown(&cx, b.bp)?;

    for seen in [Some(false), None] {
        cx.ui
            .mark_sent(b.bp, u.version, seen, &new_key("notseen"))?
            .expect(400, 2016, &format!("mark-sent seen_in_group {seen:?}"))?;
    }
    let r = db::bp(b.bp)?;
    ensure(r.state == "SEND_UNKNOWN" && r.version == u.version, || {
        format!("a 2016 mark-sent wrote: {u:?} -> {r:?}")
    })?;
    no_entry(&r, "after not-seen mark-sent")?;

    let listed = cx.ui.held_row("SEND_UNKNOWN", b.bp)?.ok_or_else(|| {
        E2eError(format!(
            "booking_post {} not in the SEND_UNKNOWN list",
            b.bp
        ))
    })?;
    ensure(listed.actions.iter().any(|a| a == "resend"), || {
        format!("FR-149: resend not offered: {listed:?}")
    })?;

    let v = cx
        .ui
        .resend(b.bp, u.version, &new_key("resend"))?
        .ok("resend after not seen")?;
    ensure(
        v.get("state").and_then(Value::as_str) == Some("SENDING"),
        || format!("resend reply {v}"),
    )?;
    let s = db::bp(b.bp)?;
    ensure(
        s.state == "SENDING" && s.manual_resends == 1 && s.auto_attempts == 0 && s.live_outbox == 1,
        || format!("after resend: {s:?}"),
    )?;
    no_entry(&s, "resend is not an ack")
}

// ---------------------------------------------------------------------
// 8. FR-146, R2-1, P14: the 10 s lease runs out (DB clock_timestamp, real
//    time) -> SEND_UNKNOWN; the late ack of that attempt posts once.
// ---------------------------------------------------------------------
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn lease_expiry_then_ack_one_entry() -> R<()> {
    let cx = setup()?;
    let _bridge = stop_bridge()?;
    let b = confirm(&cx)?;
    let c = claim(&cx, b.bp)?;
    let expired = wait_state(b.bp, "SEND_UNKNOWN", LEASE_WAIT)?;
    no_entry(&expired, "lease expired")?;
    let ob = db::outbox_rows(b.bp)?;
    ensure(
        ob.iter().any(|o| o.id == c.outbox && o.state == "UNKNOWN"),
        || format!("expired attempt's outbox row is not UNKNOWN: {ob:?}"),
    )?;

    let (key, body) = (new_key("lateack"), device_ack_body());
    let (r1, _) = ack_posted(&cx, c.outbox, &key, &body)?;
    let row = wait_state(b.bp, "POSTED", WAIT)?;
    one_entry(&row, "late ack after lease expiry")?;
    ensure(row.ack_kind.as_deref() == Some("device"), || {
        format!("{row:?}")
    })?;
    let ob = db::outbox_rows(b.bp)?;
    ensure(
        ob.iter().any(|o| o.id == c.outbox && o.state == "DONE"),
        || format!("late ack: outbox row not UNKNOWN->DONE: {ob:?}"),
    )?;
    let r2 = ack(&cx, c.outbox, &key, &body)?;
    ensure(r2.is_ok() && r2.body == r1.body, || {
        format!("repeat late ack: {r1:?} vs {r2:?}")
    })?;
    hold_steady(|| one_entry(&db::bp(b.bp)?, "late ack settle"))
}

// ---------------------------------------------------------------------
// 9. FR-144, budgets §1 (L10): confirm -> HELD_UNPOSTED with 3 pre-send
//    fails, bridge up (the test is the bridge): nearest-rank p99 <= 10 s
//    over 100 samples.
// ---------------------------------------------------------------------
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn confirm_to_held_p99() -> R<()> {
    let cx = setup()?;
    let _bridge = stop_bridge()?;
    let mut samples = Vec::with_capacity(P99_SAMPLES);
    for i in 0..P99_SAMPLES {
        let party = cx.core.create_party(Role::Client)?;
        let since = db::now_us()?;
        let t0 = ops::stopwatch();
        let body = cx
            .ui
            .confirm_s111(party, &new_key("p99"))?
            .ok("S111 confirm")?;
        let bp = match booking_post_id_of(&body) {
            Some(id) => id,
            None => wait_for("the new booking_post", WAIT, || {
                Ok(db::bp_ids_since(since)?.first().copied())
            })?,
        };
        for _ in 0..3 {
            let c = claim(&cx, bp)?;
            fail_ok(&cx, c)?;
        }
        wait_for(&format!("booking_post {bp} in the held list"), WAIT, || {
            Ok(cx.ui.held_row("HELD_UNPOSTED", bp)?.map(|_| ()))
        })?;
        let d = t0.elapsed();
        println!(
            "confirm_to_held sample {i:03}: booking_post {bp}: {} ms",
            d.as_millis()
        );
        samples.push(d);
    }
    let p50 = ops::p50_nearest_rank(&samples).ok_or_else(|| E2eError("no samples".into()))?;
    let p99 = ops::p99_nearest_rank(&samples).ok_or_else(|| E2eError("no samples".into()))?;
    println!(
        "confirm_to_held n={} p50={} ms p99={} ms (bound {} ms)",
        samples.len(),
        p50.as_millis(),
        p99.as_millis(),
        HELD_P99.as_millis()
    );
    ensure(p99 <= HELD_P99, || {
        format!("confirm -> HELD_UNPOSTED p99 {p99:?} > {HELD_P99:?} (budgets §1)")
    })
}

// ---------------------------------------------------------------------
// 10. G7 cond 2: 3001 at BEGIN and 3006 on the intent / ack-post /
//     resend COMMIT: 0 writes or the first result, never a 2nd entry.
// ---------------------------------------------------------------------

/// FR-142 intent with no sync standby (G7-2): 503 3001, nothing written;
/// the same-key retry after the standby is back gives one row.
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn fault_3001_at_begin() -> R<()> {
    let cx = setup()?;
    let _bridge = stop_bridge()?;
    let party = cx.core.create_party(Role::Client)?;
    let since = db::now_us()?;
    let key = new_key("q3001");
    // A stopped standby leaves pg_stat_replication at once (not streaming).
    let standby = Restore::stop(STANDBY)?;
    let ui = cx.ui.with_timeout(FAULT_TIMEOUT);
    ui.confirm_s111(party, &key)?
        .expect(503, 3001, "confirm with no sync standby")?;
    let ids = db::bp_ids_since(since)?;
    let ob = db::booking_outbox_since(since)?;
    ensure(ids.is_empty() && ob == 0, || {
        format!("3001 at BEGIN left writes: booking_posts {ids:?}, booking outbox rows {ob}")
    })?;
    standby.restore()?;

    let (r, seen) = retry_same_key("confirm retry after 3001", RETRY_FOR, || {
        ui.confirm_s111(party, &key)
    })?;
    let first = r.ok(&format!("same-key confirm retry (503 codes seen {seen:?})"))?;
    let ids = db::bp_ids_since(since)?;
    ensure(ids.len() == 1, || {
        format!("retry after 3001: expected 1 booking_post, got {ids:?}")
    })?;
    let again = ui.confirm_s111(party, &key)?.ok("repeat confirm")?;
    ensure(again == first, || {
        format!("repeat confirm: first {first}, now {again}")
    })?;
    let ids2 = db::bp_ids_since(since)?;
    ensure(ids2 == ids && db::booking_outbox_since(since)? == 1, || {
        format!("repeat confirm wrote again: {ids:?} -> {ids2:?}")
    })?;
    no_entry(&db::bp(ids[0])?, "intent only")
}

/// FR-142 intent COMMIT not confirmed by the paused standby (G7-2): 503
/// 3006; after unpause the same-key retry gives exactly one row.
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn fault_3006_on_intent_commit() -> R<()> {
    let cx = setup()?;
    let _bridge = stop_bridge()?;
    let party = cx.core.create_party(Role::Client)?;
    let since = db::now_us()?;
    let key = new_key("h3006i");
    let ui = cx.ui.with_timeout(FAULT_TIMEOUT);
    let paused = Restore::pause(STANDBY)?;
    ui.confirm_s111(party, &key)?
        .expect(503, 3006, "confirm with the COMMIT wait unconfirmed")?;
    paused.restore()?;

    let (r, seen) = retry_same_key("confirm retry after 3006", RETRY_FOR, || {
        ui.confirm_s111(party, &key)
    })?;
    r.ok(&format!("same-key confirm retry (503 codes seen {seen:?})"))?;
    let ids = db::bp_ids_since(since)?;
    ensure(ids.len() == 1, || {
        format!("after 3006 + retry: expected 1 booking_post, got {ids:?}")
    })?;
    let ob = db::booking_outbox_since(since)?;
    ensure(ob == 1, || {
        format!("after 3006 + retry: expected 1 booking outbox row, got {ob}")
    })?;
    let row = db::bp(ids[0])?;
    ensure(row.state == "SENDING" && row.attempt_seq == 1, || {
        format!("{row:?}")
    })?;
    no_entry(&row, "intent after 3006")
}

/// Ack/post COMMIT not confirmed (G7-2): 503 3006; the bridge's same-key
/// re-POST after unpause gives the first result and exactly one entry.
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn fault_3006_on_ack_post_commit() -> R<()> {
    let cx = setup()?;
    let _bridge = stop_bridge()?;
    let b = confirm(&cx)?;
    let c = claim(&cx, b.bp)?;
    let (key, body) = (new_key("h3006a"), device_ack_body());
    let slow = Bridge {
        timeout: FAULT_TIMEOUT,
        ..cx.bridge.clone()
    };
    let paused = Restore::pause(STANDBY)?;
    slow.ack(c.outbox, &key, &body)?
        .expect(503, 3006, "/ack with the COMMIT wait unconfirmed")?;
    paused.restore()?;

    let (r, seen) = retry_same_key("/ack retry after 3006", RETRY_FOR, || {
        slow.ack(c.outbox, &key, &body)
    })?;
    let v = r.ok(&format!("same-key /ack retry (503 codes seen {seen:?})"))?;
    ensure(parse_ack(&v)?.posted, || {
        format!("/ack retry did not post: {v}")
    })?;
    let row = wait_state(b.bp, "POSTED", WAIT)?;
    one_entry(&row, "ack-post after 3006")?;
    let again = slow.ack(c.outbox, &key, &body)?.ok("repeat /ack")?;
    ensure(again == v, || {
        format!("repeat /ack: first {v}, now {again}")
    })?;
    hold_steady(|| one_entry(&db::bp(b.bp)?, "ack-post 3006 settle"))
}

/// Clerk resend COMMIT not confirmed (G7-2): 503 3006; the same-key retry
/// gives one resend (manual_resends 1, one live outbox row), then 1 entry.
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn fault_3006_on_resend_commit() -> R<()> {
    let cx = setup()?;
    let _bridge = stop_bridge()?;
    let b = confirm(&cx)?;
    let h = to_held(&cx, b.bp)?;
    let key = new_key("h3006r");
    let ui = cx.ui.with_timeout(FAULT_TIMEOUT);
    let paused = Restore::pause(STANDBY)?;
    ui.resend(b.bp, h.version, &key)?.expect(
        503,
        3006,
        "resend with the COMMIT wait unconfirmed",
    )?;
    paused.restore()?;

    let (r, seen) = retry_same_key("resend retry after 3006", RETRY_FOR, || {
        ui.resend(b.bp, h.version, &key)
    })?;
    let v = r.ok(&format!("same-key resend retry (503 codes seen {seen:?})"))?;
    ensure(
        v.get("state").and_then(Value::as_str) == Some("SENDING"),
        || format!("resend retry reply {v}"),
    )?;
    let row = db::bp(b.bp)?;
    ensure(
        row.state == "SENDING"
            && row.manual_resends == 1
            && row.auto_attempts == 0
            && row.attempt_seq == 4
            && row.live_outbox == 1,
        || format!("resend after 3006: expected exactly one resend, got {row:?}"),
    )?;
    let c = claim(&cx, b.bp)?;
    ack_posted(&cx, c.outbox, &new_key("ack"), &device_ack_body())?;
    let posted = wait_state(b.bp, "POSTED", WAIT)?;
    one_entry(&posted, "resend 3006 then ack")?;
    ensure(posted.manual_resends == 1, || format!("{posted:?}"))
}

// ---------------------------------------------------------------------
// 11. G7 cond 2: core SIGKILLed during / after the ack-post txn; the
//     bridge's same-key re-POST gives exactly 1 entry.
// ---------------------------------------------------------------------
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn core_crash_mid_ack_post() -> R<()> {
    let cx = setup()?;
    let _bridge = stop_bridge()?;
    let b = confirm(&cx)?;
    let c = claim(&cx, b.bp)?;
    let (key, body) = (new_key("crashmid"), device_ack_body());

    let (bridge, k, bd) = (cx.bridge.clone(), key.clone(), body.clone());
    let inflight = thread::spawn(move || bridge.ack(c.outbox, &k, &bd));
    let killed = Restore::kill(CORE)?;
    // The in-flight ack may have committed or not; either way it is lost.
    let _ = inflight.join();
    killed.restore()?;

    let (r, _) = retry_same_key("/ack re-POST after the core crash", RETRY_FOR, || {
        cx.bridge.ack(c.outbox, &key, &body)
    })?;
    let v = r.ok("/ack re-POST after the core crash")?;
    ensure(parse_ack(&v)?.posted, || {
        format!("re-POST did not post: {v}")
    })?;
    let row = wait_state(b.bp, "POSTED", WAIT)?;
    one_entry(&row, "core crash mid ack-post")?;
    hold_steady(|| one_entry(&db::bp(b.bp)?, "crash mid settle"))
}

#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn core_crash_after_ack_post() -> R<()> {
    let cx = setup()?;
    let _bridge = stop_bridge()?;
    let b = confirm(&cx)?;
    let c = claim(&cx, b.bp)?;
    let (key, body) = (new_key("crashafter"), device_ack_body());
    let (r1, _) = ack_posted(&cx, c.outbox, &key, &body)?;
    one_entry(&wait_state(b.bp, "POSTED", WAIT)?, "before the core crash")?;

    Restore::kill(CORE)?.restore()?;

    let (r2, _) = retry_same_key("/ack re-POST after the core crash", RETRY_FOR, || {
        cx.bridge.ack(c.outbox, &key, &body)
    })?;
    ensure(r2.is_ok() && r2.body == r1.body, || {
        format!("re-POST after restart: expected the first result {r1:?}, got {r2:?}")
    })?;
    hold_steady(|| one_entry(&db::bp(b.bp)?, "crash after settle"))
}

// ---------------------------------------------------------------------
// 12. G7 cond 2: `/fail` answered 3004 (row lock held past the 1 s
//     lock_timeout) is retried with the same key until 200; neither
//     auto_attempts nor attempt_seq counts the 3004 replies.
// ---------------------------------------------------------------------
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn fail_3004_then_retry() -> R<()> {
    let cx = setup()?;
    let _bridge = stop_bridge()?;
    let b = confirm(&cx)?;
    let c = claim(&cx, b.bp)?;
    let key = new_key("busy");
    let body = api::fail_body(
        "holdout: send_log fsync failed",
        PRESEND,
        true,
        c.attempt_no,
    );

    // The first /fail takes the row lock and waits at COMMIT on the paused
    // standby; the bridge's same-key retry then waits > 1 s for the lock.
    let paused = Restore::pause(STANDBY)?;
    let holder = Bridge {
        timeout: FAULT_TIMEOUT,
        ..cx.bridge.clone()
    };
    let (k, bd) = (key.clone(), body.clone());
    let first = thread::spawn(move || holder.fail_send(c.outbox, &k, &bd));
    thread::sleep(Duration::from_millis(500));

    let mut replies = Vec::new();
    let start = ops::stopwatch();
    let mut busy = false;
    while start.elapsed() < Duration::from_secs(15) {
        match cx.bridge.fail_send(c.outbox, &key, &body) {
            Ok(r) => {
                let is_busy = r.status == 503 && r.code == Some(3004);
                replies.push(format!("{} {:?}", r.status, r.code));
                if is_busy {
                    busy = true;
                    break;
                }
            }
            Err(e) => replies.push(e.0),
        }
        thread::sleep(Duration::from_millis(200));
    }
    paused.restore()?;
    let _ = first.join();
    ensure(busy, || {
        format!("no 503 3004 while the row was locked; replies: {replies:?}")
    })?;

    let (r, _) = retry_same_key("/fail same-key retry", RETRY_FOR, || {
        cx.bridge.fail_send(c.outbox, &key, &body)
    })?;
    r.ok("/fail same-key retry")?;
    let row = db::bp(b.bp)?;
    ensure(
        row.state == "SENDING" && row.auto_attempts == 1 && row.attempt_seq == 2,
        || format!("3004 replies were counted: expected SENDING, auto 1, seq 2, got {row:?}"),
    )?;
    let ob = db::outbox_rows(b.bp)?;
    let failed = ob.iter().filter(|o| o.state == "FAILED_PRESEND").count();
    ensure(failed == 1 && ob.len() == 2, || {
        format!("expected attempt 1 FAILED_PRESEND and one next attempt, got {ob:?}")
    })?;
    let next = claim(&cx, b.bp)?;
    ensure(next.attempt_no == 2, || {
        format!("next attempt is {}", next.attempt_no)
    })
}

// ---------------------------------------------------------------------
// 14. G7-11, FR-110: a WA S111 booking: the inbound webhook gets the
//     bridge's 2xx before the post (outside NFR-1); the thumbs-up is
//     recorded only after POSTED, after the group post message.
// ---------------------------------------------------------------------
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn thumbs_up_after_post() -> R<()> {
    let cx = setup()?;
    let jids = cx.ui.lks_jids()?;
    let group = jids
        .iter()
        .find(|j| j.ends_with("@g.us"))
        .or_else(|| jids.first())
        .cloned()
        .ok_or_else(|| E2eError("LKS allowlist is empty".into()))?;
    let base = cx.log.max_seq()?;
    let msg_id = format!("HO{:016X}", random_u64());

    cx.stub
        .inbound(&msg_id, &group, CLERK_JID, S111_WA_TEXT, None)?;
    let replied_us = ops::host_now_us();

    let bp = wait_strict(
        &format!("a booking_post for WA message {msg_id}"),
        WAIT,
        || {
            let ids = db::bp_ids_mentioning(&msg_id)?;
            match ids.as_slice() {
                [] => Ok(None),
                [id] => Ok(Some(*id)),
                _ => fail(format!(
                    "WA message {msg_id} made {} booking_posts: {ids:?}",
                    ids.len()
                )),
            }
        },
    )?;

    let is_thumb = |r: &StubRecord| {
        r.seq > base
            && r.kind == "reaction"
            && r.path.contains(&msg_id)
            && r.has_field_value(THUMBS_UP)
    };
    // Stub first, then DB: a thumbs-up seen while the row is not yet
    // POSTED was certainly sent before the post.
    let thumb = wait_strict("the thumbs-up reaction", LEASE_WAIT, || {
        let recs = cx.log.records()?;
        let thumbs: Vec<&StubRecord> = recs.iter().filter(|r| is_thumb(r)).collect();
        let row = db::bp(bp)?;
        match thumbs.as_slice() {
            [] => Ok(None),
            [t] if row.state == "POSTED" => Ok(Some((*t).clone())),
            [t] => fail(format!(
                "G7-11: thumbs-up (seq {}) recorded while booking_post is {}",
                t.seq, row.state
            )),
            many => fail(format!(
                "{} thumbs-up reactions for one booking",
                many.len()
            )),
        }
    })?;

    let row = db::bp(bp)?;
    one_entry(&row, "WA S111 booking")?;
    let posted_at = row.posted_at_us.unwrap_or(0);
    ensure(posted_at > replied_us, || {
        format!(
            "G7-11 / NFR-1: the inbound webhook 2xx (host {replied_us} us) came after the post \
             (posted_at {posted_at} us): the reply path waited for the post"
        )
    })?;
    let posts = group_msgs(&cx, &row.chat_jid, base)?;
    ensure(posts.len() == 1, || {
        format!("expected one group post, got {posts:?}")
    })?;
    ensure(posts[0] < thumb.seq, || {
        format!(
            "thumbs-up seq {} is not after the post message seq {}",
            thumb.seq, posts[0]
        )
    })?;
    hold_steady(|| {
        let n = cx.log.records()?.iter().filter(|r| is_thumb(r)).count();
        ensure(n == 1, || format!("thumbs-up count {n}, expected 1"))?;
        one_entry(&db::bp(bp)?, "thumbs-up settle")
    })
}

// =====================================================================
// Pure helper tests (not ignored: green under a plain `cargo test`).
// =====================================================================

/// Budgets §4: Linux `kill -9 <pid>`, Windows `taskkill /F /PID <pid>`;
/// compose services are killed with `docker compose kill -s SIGKILL`.
#[test]
fn crash_kill_command() {
    let cmd = ops::kill_command(4242);
    #[cfg(unix)]
    assert_eq!(cmd.argv(), ["kill", "-9", "4242"]);
    #[cfg(windows)]
    assert_eq!(cmd.argv(), ["taskkill", "/F", "/PID", "4242"]);
    assert_eq!(
        ops::compose_kill_cmd(CORE).argv(),
        [
            "docker",
            "compose",
            "-f",
            "compose.test.yml",
            "kill",
            "-s",
            "SIGKILL",
            CORE
        ]
    );
}

/// The crash command really ends a running host process.
#[test]
fn crash_kill_command_kills_child() {
    #[cfg(unix)]
    let mut child = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .unwrap();
    #[cfg(windows)]
    let mut child = std::process::Command::new("ping")
        .args(["-n", "30", "127.0.0.1"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let start = ops::stopwatch();
    ops::run(&ops::kill_command(child.id())).unwrap();
    let status = child.wait().unwrap();
    assert!(
        !status.success(),
        "killed child exited successfully: {status}"
    );
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "child outlived the kill"
    );
}

#[test]
fn booking_post_harness_compose_commands() {
    fn with<'a>(tail: &[&'a str]) -> Vec<&'a str> {
        let pre = ["docker", "compose", "-f", "compose.test.yml"];
        pre.iter().chain(tail).copied().collect()
    }
    assert_eq!(ops::stop_cmd(BRIDGE).argv(), with(&["stop", BRIDGE]));
    assert_eq!(
        ops::up_cmd(BRIDGE).argv(),
        with(&["up", "-d", "--wait", BRIDGE])
    );
    assert_eq!(ops::pause_cmd(STANDBY).argv(), with(&["pause", STANDBY]));
    assert_eq!(
        ops::unpause_cmd(STANDBY).argv(),
        with(&["unpause", STANDBY])
    );
    let psql = db::psql_cmd("SELECT 1");
    let argv = psql.argv();
    assert_eq!(&argv[..7], &with(&["exec", "-T", db::DB_SERVICE])[..]);
    assert!(argv.contains(&"psql") && argv.contains(&"ON_ERROR_STOP=1"));
    assert_eq!(argv.last(), Some(&"SELECT 1"));
    assert!(ops::health_of(CORE).is_some_and(|(_, p)| p == "/readyz"));
    assert!(ops::health_of(STANDBY).is_none());
}

#[test]
fn booking_post_harness_p99_nearest_rank() {
    let ms = |v: u64| Duration::from_millis(v);
    let hundred: Vec<Duration> = (1..=100).rev().map(ms).collect();
    assert_eq!(ops::p99_nearest_rank(&hundred), Some(ms(99)));
    assert_eq!(ops::p50_nearest_rank(&hundred), Some(ms(50)));
    let two_hundred: Vec<Duration> = (1..=200).map(ms).collect();
    assert_eq!(ops::p99_nearest_rank(&two_hundred), Some(ms(198)));
    let mut one_slow: Vec<Duration> = vec![ms(10); 99];
    one_slow.push(ms(60_000));
    assert_eq!(ops::p99_nearest_rank(&one_slow), Some(ms(10)));
    one_slow.push(ms(60_000));
    assert_eq!(ops::p99_nearest_rank(&one_slow), Some(ms(60_000)));
    assert_eq!(ops::p99_nearest_rank(&[ms(7)]), Some(ms(7)));
    assert_eq!(ops::p99_nearest_rank(&[]), None);
    assert_eq!(ops::percentile_nearest_rank(&hundred, 101, 100), None);
}

#[test]
fn booking_post_harness_rfc3339() {
    let at = |s: u64, ms: u64| UNIX_EPOCH + Duration::from_secs(s) + Duration::from_millis(ms);
    assert_eq!(ops::rfc3339_utc(at(0, 0)), "1970-01-01T00:00:00.000Z");
    assert_eq!(
        ops::rfc3339_utc(at(951_782_400, 5)),
        "2000-02-29T00:00:00.005Z"
    );
    assert_eq!(
        ops::rfc3339_utc(at(1_700_000_000, 123)),
        "2023-11-14T22:13:20.123Z"
    );
    assert_eq!(
        ops::rfc3339_utc(at(1_798_761_599, 999)),
        "2026-12-31T23:59:59.999Z"
    );
}

#[test]
fn booking_post_harness_db_rows() {
    let rows =
        db::parse_rows("7|POSTED|2|0|3|5|device|<null>|<null>|100|200|120363@g.us|1|0|0\n\n");
    assert_eq!(rows.len(), 1);
    let b = db::parse_bp(&rows[0]).unwrap();
    assert_eq!(b.id, 7);
    assert_eq!(b.state, "POSTED");
    assert_eq!(
        (b.auto_attempts, b.manual_resends, b.attempt_seq, b.version),
        (2, 0, 3, 5)
    );
    assert_eq!(b.ack_kind.as_deref(), Some("device"));
    assert_eq!(b.acked_by, None);
    assert_eq!(b.seen_in_group, None);
    assert_eq!((b.ack_at_us, b.posted_at_us), (Some(100), Some(200)));
    assert_eq!((b.trades, b.live_outbox, b.held_alerts), (1, 0, 0));
    let clerk = db::parse_rows("8|POSTED|0|1|4|9|clerk|holdout-e2e|t|1|2|g|1|0|0\r\n");
    assert_eq!(db::parse_bp(&clerk[0]).unwrap().seen_in_group, Some(true));
    assert!(db::parse_bp(&db::parse_rows("9|SENDING|x|0|1|1")[0]).is_err());
    assert!(db::parse_bp(&db::parse_rows("9|SENDING")[0]).is_err());
    let sql = db::bp_sql(42);
    assert!(sql.contains("WHERE bp.id = 42") && sql.contains("FROM trade t"));
    assert!(db::bp_ids_mentioning("x'; DROP TABLE trade; --").is_err());
}

#[test]
fn booking_post_harness_bodies() {
    let a = api::ack_body("G1", "s", "a", "b", "c");
    assert_eq!(
        a.to_string(),
        r#"{"gowa_msg_id":"G1","sent_at":"s","t0":"a","t1":"b","t7":"c"}"#
    );
    let f = api::fail_body("r", "local_log", true, 2);
    assert_eq!(
        f.to_string(),
        r#"{"attempt_no":2,"class":"local_log","definitive":true,"reason":"r"}"#
    );
    let u = api::unknown_body("r", 1);
    assert_eq!(
        u.to_string(),
        r#"{"attempt_no":1,"phase":"ATTEMPTING","reason":"r"}"#
    );
    assert_eq!(api::resend_body(4).to_string(), r#"{"expected_version":4}"#);
    assert_eq!(
        api::mark_sent_body(3, Some(true), Some("n")).to_string(),
        r#"{"expected_version":3,"note":"n","seen_in_group":true}"#
    );
    assert_eq!(
        api::mark_sent_body(3, None, None).to_string(),
        r#"{"expected_version":3}"#
    );
    assert_eq!(
        api::drop_body(2, "x").to_string(),
        r#"{"expected_version":2,"reason":"x"}"#
    );
    let s = api::s111_body(9);
    assert_eq!(s.get("counterparty_id").and_then(Value::as_i64), Some(9));
    assert_eq!(s.get("mcx_paise").and_then(Value::as_str), Some("15375200"));
    assert_eq!(
        s.get("premium_paise").and_then(Value::as_str),
        Some("-30000")
    );
    assert_eq!(
        s["qty"].get("value").and_then(Value::as_str),
        Some("9550000")
    );
}

#[test]
fn booking_post_harness_parsers() {
    use crate::outbound::http::parse_response;
    use crate::outbound::json::parse;

    let held = parse(br#"{"items":[{"id":5,"state":"HELD_UNPOSTED","age_s":3,"auto_attempts":3,"manual_resends":0,"last_reason":"r","actions":["resend","mark_sent","drop"]}]}"#).unwrap();
    let rows = api::parse_held_rows(&held).unwrap();
    assert_eq!(rows[0].id, 5);
    assert_eq!(rows[0].auto_attempts, 3);
    assert_eq!(rows[0].actions, ["resend", "mark_sent", "drop"]);
    let no_actions =
        parse(br#"[{"id":5,"state":"X","auto_attempts":0,"manual_resends":0}]"#).unwrap();
    assert!(api::parse_held_rows(&no_actions).is_err());

    let al = parse(br#"{"held":2,"send_unknown":1,"unhanded_60s":0,"oldest_age_s":9}"#).unwrap();
    assert_eq!(api::parse_alerts(&al).unwrap().held, 2);
    assert!(api::parse_alerts(&parse(br#"{"held":2}"#).unwrap()).is_err());

    let pull = parse(br#"{"items":[{"id":11,"kind":"booking_post","chat_jid":"g","reply_to":null,"booking_post_id":"5","lease_remaining_ms":9950}],"next_cursor":null}"#).unwrap();
    let it = &api::parse_pull(&pull).unwrap()[0];
    assert_eq!(
        (it.id, it.booking_post_id, it.lease_remaining_ms),
        (11, Some(5), Some(9950))
    );

    let ack = parse(br#"{"booking_post_id":5,"state":"POSTED","posted":true}"#).unwrap();
    assert!(api::parse_ack(&ack).unwrap().posted);
    assert!(api::parse_ack(&parse(br#"{"state":"POSTED"}"#).unwrap()).is_err());

    assert_eq!(
        api::booking_post_id_of(&parse(br#"{"id":1,"booking_post_id":8}"#).unwrap()),
        Some(8)
    );
    assert_eq!(
        api::booking_post_id_of(&parse(br#"{"booking_post":{"id":"9"}}"#).unwrap()),
        Some(9)
    );
    assert_eq!(
        api::booking_post_id_of(&parse(br#"{"id":1}"#).unwrap()),
        None
    );

    let problem = r#"{"code":"HELD","code_num":3006,"status":503,"title":"held"}"#;
    let raw = format!(
        "HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/problem+json\r\nContent-Length: {}\r\n\r\n{problem}",
        problem.len()
    );
    let r = api::parse_reply(&parse_response(raw.as_bytes()).unwrap());
    assert_eq!((r.status, r.code), (503, Some(3006)));
    assert!(r.is_retryable() && !r.is_ok());
    assert!(r.expect(503, 3006, "t").is_ok());
    assert!(r.expect(503, 3001, "t").is_err());

    let recs = parse("[{\"seq\":4,\"kind\":\"reaction\",\"path\":\"/message/HOAB/reaction\",\"fields\":{\"phone\":\"120363@g.us\",\"emoji\":\"\u{1F44D}\"},\"message_id\":\"m4\",\"received_at\":\"t\"}]".as_bytes()).unwrap();
    let rec = &api::parse_stub_records(&recs).unwrap()[0];
    assert_eq!(
        (rec.seq, rec.kind.as_str(), rec.phone.as_str()),
        (4, "reaction", "120363@g.us")
    );
    assert!(rec.path.contains("HOAB") && rec.has_field_value(THUMBS_UP));
    assert!(!rec.has_field_value("\u{1F440}"));
}
