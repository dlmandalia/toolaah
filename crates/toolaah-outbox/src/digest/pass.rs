//! One digest pass for the core-bin `scheduler` worker (04-lld/02-w2-core-bin.md `scheduler`; FR-65).

use std::time::Duration;

use toolaah_clock::{Clock, IstDate, UtcTime};
use toolaah_ports::{Db, Error, ErrorCode, FieldErr, Outbox, OutboxKind};
use toolaah_types::OutboxId;

use super::payload::digest_payload;
use super::source::DigestSource;
use super::time::{days_from_civil, due_on_day};

/// What one pass did and when the next one is due.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PassOutcome {
    /// The IST date and outbox row queued by this pass, or `None` when nothing was queued.
    pub queued: Option<(IstDate, OutboxId)>,
    /// The next 21:00 IST (UTC instant).
    pub next_due: UtcTime,
    /// `next_due - now`, for the caller's `Clock::sleep_until` deadline.
    pub wait: Duration,
}

fn overflow() -> Error {
    Error::new(ErrorCode::Internal, "digest due time out of range")
}

fn outcome(
    queued: Option<(IstDate, OutboxId)>,
    now: UtcTime,
    next_due: UtcTime,
) -> Result<PassOutcome, Error> {
    let micros = next_due
        .unix_micros()
        .checked_sub(now.unix_micros())
        .and_then(|d| u64::try_from(d).ok())
        .ok_or_else(overflow)?;
    Ok(PassOutcome {
        queued,
        next_due,
        wait: Duration::from_micros(micros),
    })
}

/// Runs one digest pass: at or after 21:00 IST, queues one `digest` row for today's IST date unless
/// one is already queued; returns the next 21:00 IST. Every error writes nothing (04-lld/00-error-codes §3).
pub async fn run_pass(
    clock: &dyn Clock,
    db: &dyn Db,
    outbox: &dyn Outbox,
    source: &dyn DigestSource,
    group_id: &str,
) -> Result<PassOutcome, Error> {
    if group_id.trim().is_empty() {
        let mut err = Error::new(ErrorCode::Validation, "group_id is empty");
        err.fields.push(FieldErr::new("group_id", "required"));
        return Err(err);
    }

    let now = clock.now_utc();
    let date = IstDate::from_utc(now);
    let days = days_from_civil(date).ok_or_else(overflow)?;
    let due_today = due_on_day(days).ok_or_else(overflow)?;
    if now < due_today {
        return outcome(None, now, due_today);
    }
    let next_due = days
        .checked_add(1)
        .and_then(due_on_day)
        .ok_or_else(overflow)?;
    let done = outcome(None, now, next_due)?;

    let mut tx = db.tx().await?;
    if source.digest_queued(&mut tx, date).await? {
        // Nothing written; dropping the txn rolls it back.
        return Ok(done);
    }
    let figures = source.day_figures(&mut tx, date, now).await?;
    let payload = digest_payload(date, group_id, &figures)?;
    let id = outbox.enqueue(&mut tx, OutboxKind::Digest, payload).await?;
    tx.commit().await?;
    Ok(PassOutcome {
        queued: Some((date, id)),
        ..done
    })
}
