//! FR-72 premium reminder, end to end (CR-169, D-649; after CR-168): core
//! scheduler, outbox, bridge and the GOWA stub.
//!
//! A trade awaits its premium when it has MCX and no premium. Once it has
//! waited N minutes (Settings `reminder.premium_min`, read, never assumed),
//! core queues one `reminder` row, which becomes one `wa_reply` "Premium
//! pending for <ref>: waiting <m> min." to LKS Bullion, no later than
//! N + 1 min of fake time (CR-168). A failed send is retried and recovers.
//!
//! `waiting_since` is `trade.created_at`, DB real time, while the fake clock
//! sits on 27-11, so each AT sets `created_at` to the core fake now T0 by
//! psql after booking over HTTP. Core and bridge clocks only move together
//! (`Clock::advance`), in steps of `STEP_MS`. Every count is scoped to the
//! AT's own refs, so leftovers from other ATs or runs cannot change it.

use std::thread;
use std::time::Duration;

use super::api::{
    self, Booking, Ctx, E2eError, OutboxState, R, STEP_MS, Seen, check, eventually, fail,
    reminder_replies, reminder_rows, step_until, steadily,
};
use super::fixture::{
    DATE_30_11, GC16_SELL_MCX_PAISE, GC16_SELL_PREM_PAISE, KG_E4, STUB, TODAY_27_11,
};
use crate::booking_post::ops::{self, Restore};

/// One minute of fake time in microseconds.
const MIN_US: i64 = 60_000_000;
/// Real pause after each clock step, so scheduler and outbox workers run.
const STEP_PAUSE: Duration = Duration::from_millis(500);
/// Real pause after each clock step of a long wait (stub down or back).
const WAIT_PAUSE: Duration = Duration::from_secs(2);
/// Longest real wait, clocks held at T0 + N + 1 min, for the reminder to be
/// sent and its rows `DONE`.
const HOLD_MAX: Duration = Duration::from_secs(60);
/// Real pause between polls while the clocks are held.
const HOLD_PAUSE: Duration = Duration::from_millis(500);
/// Fake minutes after the reminder in which no second one may come: one
/// scheduler pass per fake minute (CR-168), so at least 5 passes.
const AFTER_MIN: i64 = 5;
/// Clock steps of the settle window after AT 2's row is `DONE`.
const SETTLE_STEPS: u32 = 9;
/// Failed attempts the `wa_reply` may have when the stub starts again:
/// well below the 10 that end it `DEAD`, so recovery is the normal retry.
const MAX_ATTEMPTS_AT_RESTORE: i64 = 5;

/// LKS Bullion sends that are the reminder of `reference`.
fn bullion_reminders(ctx: &Ctx, reference: &str) -> R<usize> {
    Ok(ctx
        .stub
        .sends_to(&ctx.bullion)?
        .iter()
        .filter(|s| api::is_reminder_for(s, reference))
        .count())
}

/// Sends to any chat that are the reminder of `reference`.
fn all_reminders(ctx: &Ctx, reference: &str) -> R<usize> {
    Ok(ctx
        .stub
        .sends()?
        .iter()
        .filter(|s| api::is_reminder_for(s, reference))
        .count())
}

fn states(rows: &[OutboxState]) -> String {
    let s: Vec<String> = rows
        .iter()
        .map(|r| format!("#{} {} attempts={}", r.id, r.state, r.attempts))
        .collect();
    format!("[{}]", s.join(", "))
}

/// Exactly one row, in `state`.
fn one_in(rows: &[OutboxState], state: &str) -> bool {
    matches!(rows, [r] if r.state == state)
}

/// A silver party and one INCOMPLETE trade (MCX, no premium); its id and ref.
fn incomplete_trade(ctx: &Ctx) -> R<(i64, String)> {
    let client = ctx.core.create_party("client")?;
    let id = ctx
        .core
        .book_incomplete("sell", client, KG_E4, GC16_SELL_MCX_PAISE, DATE_30_11)?;
    let reference = ctx.core.trade(id)?.reference;
    check(
        reference.starts_with("T-"),
        format!("INCOMPLETE trade {id} has ref {reference:?}"),
    )?;
    Ok((id, reference))
}

/// Steps both clocks (`STEP_MS`, the last step shorter) up to `limit_us`
/// and never past it, calling `each` with core's now after every step.
/// Returns core's now at the end.
fn ramp(ctx: &Ctx, limit_us: i64, mut each: impl FnMut(i64) -> R<()>) -> R<i64> {
    let mut now = ctx.clock.advance(0)?;
    loop {
        let ms = api::next_step_ms(now, limit_us);
        if ms == 0 {
            return Ok(now);
        }
        now = ctx.clock.advance(ms)?;
        thread::sleep(STEP_PAUSE);
        each(now)?;
    }
}

/// One clock step of a long wait: both clocks `STEP_MS`, then `WAIT_PAUSE`.
fn wait_step(ctx: &Ctx) -> R<i64> {
    let now = ctx.clock.advance(STEP_MS)?;
    thread::sleep(WAIT_PAUSE);
    Ok(now)
}

/// No `reminder` row for `trade` yet (before T0 + N).
fn not_yet(trade: i64, at: &str) -> R<()> {
    let rows = reminder_rows(trade)?;
    check(
        rows.is_empty(),
        format!("trade {trade}: reminder row before T0 + N, at {at}: {}", states(&rows)),
    )
}

/// The priced trade has no reminder: no row, no `wa_reply`, no send.
fn never_reminded(ctx: &Ctx, trade: i64, reference: &str) -> R<()> {
    let rows = reminder_rows(trade)?;
    check(
        rows.is_empty(),
        format!("priced trade {reference}: reminder rows {}", states(&rows)),
    )?;
    let replies = reminder_replies(reference)?;
    check(
        replies.is_empty(),
        format!("priced trade {reference}: reminder wa_reply rows {}", states(&replies)),
    )?;
    let n = all_reminders(ctx, reference)?;
    check(n == 0, format!("priced trade {reference}: {n} reminder sends"))
}

/// Exactly one reminder for `reference` (trade `trade`): one send to LKS
/// Bullion and none elsewhere, one `reminder` row and one matching
/// `wa_reply` row, both `DONE`.
fn reminded_once(ctx: &Ctx, trade: i64, reference: &str) -> R<()> {
    let bullion = bullion_reminders(ctx, reference)?;
    let all = all_reminders(ctx, reference)?;
    check(
        bullion == 1 && all == 1,
        format!("{reference}: want exactly 1 reminder send (to LKS Bullion), got {bullion} to LKS Bullion, {all} in all"),
    )?;
    let rows = reminder_rows(trade)?;
    check(
        one_in(&rows, "DONE"),
        format!("{reference}: want exactly 1 DONE reminder row, got {}", states(&rows)),
    )?;
    let replies = reminder_replies(reference)?;
    check(
        one_in(&replies, "DONE"),
        format!("{reference}: want exactly 1 DONE reminder wa_reply row, got {}", states(&replies)),
    )
}

/// FR-72 e2e (a): an INCOMPLETE trade gets exactly one "Premium pending
/// for <ref>:" send in LKS Bullion by T0 + N + 1 min of fake time, none
/// before T0 + N, and never a second; a priced trade in the same window
/// gets none.
#[test]
#[ignore = "needs a running compose.test.yml stack; see notes/mod.rs"]
fn at_fr_72_e2e_a() -> R<()> {
    let ctx = Ctx::start(TODAY_27_11)?;
    let (waiting, reference) = incomplete_trade(&ctx)?;
    let client = ctx.core.create_party("client")?;
    let priced = ctx.core.book(&Booking {
        side: "sell",
        party: client,
        qty_e4: KG_E4,
        mcx_paise: GC16_SELL_MCX_PAISE,
        premium_paise: GC16_SELL_PREM_PAISE,
        promised_date: DATE_30_11,
    })?;
    let priced_ref = ctx.core.trade(priced)?.reference;
    check(
        priced_ref.starts_with("T-") && priced_ref != reference,
        format!("priced trade {priced} has ref {priced_ref:?} (INCOMPLETE {reference})"),
    )?;

    let t0 = ctx.clock.advance(0)?;
    api::align_created_at(&[waiting, priced], t0)?;
    let n = ctx.core.reminder_min()?;
    let due = t0 + n * MIN_US;
    let limit = due + MIN_US;

    // Up to T0 + N + 1 min, no further: no reminder before T0 + N.
    ramp(&ctx, limit, |now| {
        if now < due {
            not_yet(waiting, &format!("T0 + {} s (N = {n} min)", (now - t0) / 1_000_000))?;
        }
        never_reminded(&ctx, priced, &priced_ref)
    })?;

    // Clocks held at T0 + N + 1 min: the send and both DONE rows.
    let watch = ops::stopwatch();
    while let Err(last) = reminded_once(&ctx, waiting, &reference) {
        let held = ctx.clock.advance(0)?;
        check(
            held <= limit,
            format!("fake clock passed T0 + N + 1 min ({} us over) while held", held - limit),
        )?;
        if watch.elapsed() >= HOLD_MAX {
            return fail(format!(
                "FR-72: {reference} not reminded by T0 + N + 1 min (N = {n} min; clocks held {}s real): {last}",
                HOLD_MAX.as_secs()
            ));
        }
        thread::sleep(HOLD_PAUSE);
    }
    never_reminded(&ctx, priced, &priced_ref)?;

    // AFTER_MIN more fake minutes: still exactly one, and none for the priced trade.
    ramp(&ctx, limit + AFTER_MIN * MIN_US, |_| {
        never_reminded(&ctx, priced, &priced_ref)
    })?;
    steadily("FR-72: no second reminder", || {
        reminded_once(&ctx, waiting, &reference)?;
        never_reminded(&ctx, priced, &priced_ref)
    })
}

/// FR-72 e2e (b): with the stub stopped the reminder's `wa_reply` fails and
/// is not `DONE`; once the stub is back the normal retry makes it `DONE`,
/// sent exactly once (no admin route is called).
#[test]
#[ignore = "needs a running compose.test.yml stack; see notes/mod.rs"]
fn at_fr_72_e2e_b() -> R<()> {
    let ctx = Ctx::start(TODAY_27_11)?;
    // Started again on every exit path, a failed assertion included.
    let stub = Restore::stop(STUB).map_err(|e| E2eError(format!("stop {STUB}: {}", e.0)))?;
    check(
        ctx.stub.sends().is_err(),
        format!("{STUB} still answers after the stop"),
    )?;

    let (waiting, reference) = incomplete_trade(&ctx)?;
    let t0 = ctx.clock.advance(0)?;
    api::align_created_at(&[waiting], t0)?;
    let n = ctx.core.reminder_min()?;
    let due = t0 + n * MIN_US;
    ramp(&ctx, due + MIN_US, |now| {
        if now < due {
            not_yet(waiting, &format!("T0 + {} s (N = {n} min)", (now - t0) / 1_000_000))?;
        }
        Ok(())
    })?;

    // Stub down: the reminder is queued, its wa_reply fails at least once.
    let watch = ops::stopwatch();
    let failed = step_until(
        &format!("FR-72: {reference} wa_reply with a failed attempt while {STUB} is down"),
        api::FIRST_FAILURE_MAX,
        || watch.elapsed(),
        || wait_step(&ctx),
        |_| {
            let rows = reminder_rows(waiting)?;
            let replies = reminder_replies(&reference)?;
            check(
                rows.len() <= 1 && replies.len() <= 1,
                format!("{reference}: more than one reminder: rows {}, wa_reply {}", states(&rows), states(&replies)),
            )?;
            check(
                !replies.iter().any(|r| r.state == "DONE" || r.state == "DEAD"),
                format!("{reference}: wa_reply {} while {STUB} is down", states(&replies)),
            )?;
            Ok(match replies.as_slice() {
                [r] if one_in(&rows, "DONE") && r.attempts >= 1 => Seen::Done(r.clone()),
                _ => Seen::Not(format!("reminder {}, wa_reply {}", states(&rows), states(&replies))),
            })
        },
    )?;
    check(
        failed.state != "DONE" && failed.state != "DEAD",
        format!("{reference}: wa_reply {failed:?} with {STUB} down"),
    )?;
    check(
        failed.attempts <= MAX_ATTEMPTS_AT_RESTORE,
        format!("{reference}: {} attempts before the stub is back (want at most {MAX_ATTEMPTS_AT_RESTORE})", failed.attempts),
    )?;
    stub.restore()
        .map_err(|e| E2eError(format!("start {STUB} again: {}", e.0)))?;

    // Stub back: the normal retry delivers the same row.
    let watch = ops::stopwatch();
    let delivered = step_until(
        &format!("FR-72: {reference} wa_reply #{} DONE after {STUB} is back", failed.id),
        api::RECOVERY_MAX,
        || watch.elapsed(),
        || wait_step(&ctx),
        |_| {
            let replies = reminder_replies(&reference)?;
            match replies.as_slice() {
                [r] if r.id != failed.id => fail(format!("{reference}: wa_reply #{} replaced by #{}", failed.id, r.id)),
                [r] if r.state == "DEAD" => fail(format!("{reference}: wa_reply went DEAD: {r:?}")),
                [r] if r.state == "DONE" => Ok(Seen::Done(r.clone())),
                [r] => Ok(Seen::Not(format!("wa_reply #{} {} attempts={}", r.id, r.state, r.attempts))),
                _ => fail(format!("{reference}: want exactly 1 reminder wa_reply, got {}", states(&replies))),
            }
        },
    )?;
    check(
        delivered.attempts < 10,
        format!("{reference}: DONE only after {} attempts", delivered.attempts),
    )?;

    eventually(&format!("FR-72: the {reference} reminder send in LKS Bullion"), || {
        Ok((bullion_reminders(&ctx, &reference)? >= 1).then_some(()))
    })?;
    reminded_once(&ctx, waiting, &reference)?;
    // Settle, clocks still moving: no second send, row or wa_reply.
    for _ in 0..SETTLE_STEPS {
        wait_step(&ctx)?;
        reminded_once(&ctx, waiting, &reference)?;
    }
    steadily("FR-72: one reminder after recovery", || {
        reminded_once(&ctx, waiting, &reference)
    })
}
