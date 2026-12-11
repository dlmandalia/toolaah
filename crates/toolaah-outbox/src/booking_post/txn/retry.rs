//! Retry txn (`/fail`, txn §4; L5, L7; FR-145). Only a definitive failure whose class is in
//! `gowa_presend_class` counts (else 2018, nothing written). Recheck `state = 'SENDING' AND
//! auto_attempts < 3 AND outbox.attempt_no = attempt_seq AND outbox.state = 'CLAIMED'` (else 2014,
//! nothing written). Then `auto_attempts + 1`, `attempt_seq + 1`, the failed row `FAILED_PRESEND`, and
//! the next row with `not_before = clock_timestamp() + 1 s | 2 s + jitter <= 250 ms`. The third fail
//! holds instead (no next row).

use std::time::Duration;

use toolaah_clock::UtcTime;
use toolaah_types::OutboxId;

use super::super::{
    BookingPostError, BookingPostId, BookingPostStore, BpPatch, BpResult, BpState, NewOutbox,
    OutboxState,
};
use super::hold;
use crate::queue::Jitter;

/// Most automatic attempts (T3 `auto_attempts <= 3`).
pub const MAX_AUTO: u8 = 3;
/// Backoff after the first and second fail (txn §4).
pub const BACKOFF: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(2)];
/// Most jitter added to a backoff (txn §4).
pub const JITTER_MAX: Duration = Duration::from_millis(250);

/// `POST /v1/wa/outbox/{id}/fail` (-api.md §1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fail {
    pub outbox_id: OutboxId,
    pub class: String,
    pub definitive: bool,
    pub attempt_no: u32,
}

/// What a `/fail` did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailOutcome {
    /// Next attempt queued.
    Retrying {
        id: BookingPostId,
        next: OutboxId,
        not_before: UtcTime,
    },
    /// Third fail: HELD_UNPOSTED; `alerted` is false when the alert was rolled back.
    Held { id: BookingPostId, alerted: bool },
}

/// `/fail` in `tx`.
pub async fn run<S: BookingPostStore>(
    store: &S,
    tx: &mut S::Txn,
    jitter: &dyn Jitter,
    fail: Fail,
) -> BpResult<FailOutcome> {
    if !fail.definitive || !store.presend_class(tx, &fail.class).await? {
        return Err(BookingPostError::NotPresend);
    }
    let row = store
        .outbox_row(tx, fail.outbox_id)
        .await?
        .ok_or(BookingPostError::Guard("bp_outbox_missing"))?;
    let bp = store
        .lock_bp(tx, row.booking_post_id)
        .await?
        .ok_or(BookingPostError::Guard("bp_missing"))?;
    let current = bp.state == BpState::Sending
        && bp.auto_attempts < MAX_AUTO
        && row.attempt_no == bp.attempt_seq
        && row.attempt_no == fail.attempt_no
        && row.state == OutboxState::Claimed;
    if !current {
        return Err(BookingPostError::State { cur: bp.state });
    }
    let auto = bp.auto_attempts + 1;
    let out = if auto >= MAX_AUTO {
        let held = hold::run(store, tx, &bp, auto).await?;
        mark_failed(store, tx, row.id).await?;
        FailOutcome::Held {
            id: bp.id,
            alerted: held.alerted,
        }
    } else {
        let mut patch = BpPatch::to(BpState::Sending);
        patch.auto_attempts = Some(auto);
        patch.attempt_seq = Some(bp.attempt_seq + 1);
        let next_bp = store
            .cas(tx, bp.id, &[BpState::Sending], bp.version, patch)
            .await?
            .ok_or(BookingPostError::State { cur: bp.state })?;
        mark_failed(store, tx, row.id).await?;
        let not_before = not_before(store.clock_timestamp(), auto, jitter)?;
        let next = store
            .insert_outbox(
                tx,
                NewOutbox {
                    booking_post_id: bp.id,
                    attempt_no: next_bp.attempt_seq,
                    idem_key: bp.idem_key.clone(),
                    not_before,
                },
            )
            .await?;
        FailOutcome::Retrying {
            id: bp.id,
            next,
            not_before,
        }
    };
    store.ledger_head(tx).await?;
    Ok(out)
}

async fn mark_failed<S: BookingPostStore>(
    store: &S,
    tx: &mut S::Txn,
    id: OutboxId,
) -> BpResult<()> {
    let moved = store
        .set_outbox(
            tx,
            id,
            &[OutboxState::Claimed],
            OutboxState::FailedPresend,
            None,
        )
        .await?;
    if moved {
        Ok(())
    } else {
        Err(BookingPostError::State {
            cur: BpState::Sending,
        })
    }
}

/// `clock_timestamp() + BACKOFF[auto - 1] + jitter` (jitter clamped to 250 ms).
pub fn not_before(now: UtcTime, auto: u8, jitter: &dyn Jitter) -> BpResult<UtcTime> {
    let base = BACKOFF
        .get(usize::from(auto.saturating_sub(1)))
        .copied()
        .unwrap_or(Duration::ZERO);
    let delay = base.saturating_add(jitter.sample(JITTER_MAX).min(JITTER_MAX));
    now.checked_add(delay)
        .ok_or(BookingPostError::Db(toolaah_ports::ErrorCode::Internal))
}

/// `/fail` in SQL: `booking_post < [hold] < outbox < ledger_head`.
#[cfg(feature = "postgres")]
pub mod pg {
    use std::time::Duration;

    use sqlx::{Postgres, Transaction};
    use toolaah_types::OutboxId;

    use super::super::super::{BookingPostError, BookingPostId, BpResult, BpState};
    use super::super::{db, hold, state};
    use super::{Fail, FailOutcome, MAX_AUTO};

    /// `/fail` in `tx`; `delay_micros` is the backoff plus jitter for this fail.
    pub async fn run(
        tx: &mut Transaction<'_, Postgres>,
        fail: &Fail,
        delay: Duration,
    ) -> BpResult<FailOutcome> {
        let (presend,): (bool,) =
            sqlx::query_as("SELECT EXISTS (SELECT 1 FROM gowa_presend_class WHERE class = $1)")
                .bind(&fail.class)
                .fetch_one(&mut **tx)
                .await
                .map_err(db)?;
        if !fail.definitive || !presend {
            return Err(BookingPostError::NotPresend);
        }
        let row: Option<(i64, i32, String)> = sqlx::query_as(
            "SELECT booking_post_id, attempt_no, state FROM outbox \
             WHERE id = $1 AND kind = 'booking_post'",
        )
        .bind(fail.outbox_id.get())
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        let Some((bp_id, attempt_no, outbox_state)) = row else {
            return Err(BookingPostError::Guard("bp_outbox_missing"));
        };
        let bp: Option<(String, i16, i32, i32, String)> = sqlx::query_as(
            "SELECT state, auto_attempts, attempt_seq, version, idem_key FROM booking_post \
             WHERE id = $1 FOR NO KEY UPDATE",
        )
        .bind(bp_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        let Some((cur, auto, seq, version, idem_key)) = bp else {
            return Err(BookingPostError::Guard("bp_missing"));
        };
        let cur = state(&cur)?;
        let current = cur == BpState::Sending
            && auto < i16::from(MAX_AUTO)
            && attempt_no == seq
            && i64::from(attempt_no) == i64::from(fail.attempt_no)
            && outbox_state == "CLAIMED";
        if !current {
            return Err(BookingPostError::State { cur });
        }
        let id = BookingPostId::new(bp_id);
        let out = if auto + 1 >= i16::from(MAX_AUTO) {
            let alerted = hold::pg::run(tx, id, version, auto + 1).await?;
            failed(tx, fail.outbox_id).await?;
            FailOutcome::Held { id, alerted }
        } else {
            sqlx::query(
                "UPDATE booking_post SET auto_attempts = auto_attempts + 1, \
                 attempt_seq = attempt_seq + 1, version = version + 1 \
                 WHERE id = $1 AND version = $2 AND state = 'SENDING'",
            )
            .bind(bp_id)
            .bind(version)
            .execute(&mut **tx)
            .await
            .map_err(db)?;
            failed(tx, fail.outbox_id).await?;
            let micros = i64::try_from(delay.as_micros()).unwrap_or(i64::MAX);
            let (next, not_before): (i64, i64) = sqlx::query_as(
                "INSERT INTO outbox (kind, payload, booking_post_id, attempt_no, idem_key, state, \
                 due_at) SELECT 'booking_post', b.payload, b.id, b.attempt_seq, b.idem_key, 'NEW', \
                 clock_timestamp() + $3 * interval '1 microsecond' FROM booking_post b \
                 WHERE b.id = $1 AND b.idem_key = $2 \
                 RETURNING id, (extract(epoch FROM due_at) * 1000000)::bigint",
            )
            .bind(bp_id)
            .bind(&idem_key)
            .bind(micros)
            .fetch_one(&mut **tx)
            .await
            .map_err(db)?;
            FailOutcome::Retrying {
                id,
                next: OutboxId::new(next),
                not_before: toolaah_clock::UtcTime::from_unix_micros(not_before),
            }
        };
        sqlx::query("SELECT last_seq FROM ledger_head WHERE id = 1 FOR UPDATE")
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        Ok(out)
    }

    /// The failed row `CLAIMED -> FAILED_PRESEND`.
    async fn failed(tx: &mut Transaction<'_, Postgres>, id: OutboxId) -> BpResult<()> {
        let done = sqlx::query(
            "UPDATE outbox SET state = 'FAILED_PRESEND', claim_until = NULL \
             WHERE id = $1 AND state = 'CLAIMED'",
        )
        .bind(id.get())
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        if done.rows_affected() == 1 {
            Ok(())
        } else {
            Err(BookingPostError::State {
                cur: BpState::Sending,
            })
        }
    }
}
