//! Expiry txn (`/unknown` and the sweeper, txn §4; L7, R2-4, R2-5; FR-147). Recheck `state =
//! 'SENDING' AND outbox.attempt_no = attempt_seq AND outbox.state = 'CLAIMED'`, and for the sweeper
//! `claim_until < clock_timestamp()` (never `now()`); else 2014, nothing written. Then SEND_UNKNOWN,
//! the outbox row terminal `UNKNOWN` and a `send_unknown` alert. No path sets a row of this kind back
//! to `NEW` or `DEAD`, and nothing resends from SEND_UNKNOWN; a late ack still posts (R2-1).

use toolaah_types::OutboxId;

use super::super::{
    AlertKind, BookingPostError, BookingPostId, BookingPostStore, BpPatch, BpResult, BpState,
    OutboxRow, OutboxState,
};

/// `POST /v1/wa/outbox/{id}/unknown` (-api.md §1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unknown {
    pub outbox_id: OutboxId,
    pub attempt_no: u32,
}

/// `/unknown` in `tx`.
pub async fn unknown<S: BookingPostStore>(
    store: &S,
    tx: &mut S::Txn,
    req: Unknown,
) -> BpResult<BookingPostId> {
    let row = store
        .outbox_row(tx, req.outbox_id)
        .await?
        .ok_or(BookingPostError::Guard("bp_outbox_missing"))?;
    if row.attempt_no != req.attempt_no {
        let cur = store
            .lock_bp(tx, row.booking_post_id)
            .await?
            .map_or(BpState::Sending, |b| b.state);
        return Err(BookingPostError::State { cur });
    }
    expire_row(store, tx, &row, false).await
}

/// One sweeper txn: the oldest `CLAIMED` row of a SENDING row's current attempt whose lease ended
/// before `clock_timestamp()`, expired in `tx`; `None` when there is none. One row per txn keeps
/// F8: a second row's `booking_post` lock would follow this row's `outbox` write.
pub async fn sweep_one<S: BookingPostStore>(
    store: &S,
    tx: &mut S::Txn,
) -> BpResult<Option<BookingPostId>> {
    for row in store.expired_claims(tx, store.clock_timestamp()).await? {
        let current = store
            .lock_bp(tx, row.booking_post_id)
            .await?
            .is_some_and(|b| b.state == BpState::Sending && b.attempt_seq == row.attempt_no);
        if current {
            return expire_row(store, tx, &row, true).await.map(Some);
        }
    }
    Ok(None)
}

/// The sweeper (cadence <= 1 s): `sweep_one` in its own txn until none is left; returns the rows
/// it expired.
pub async fn sweep<S: BookingPostStore>(store: &S) -> BpResult<Vec<BookingPostId>> {
    let mut expired = Vec::new();
    loop {
        let mut tx = store.begin().await?;
        let Some(id) = sweep_one(store, &mut tx).await? else {
            return Ok(expired);
        };
        store.commit(tx).await?;
        expired.push(id);
    }
}

async fn expire_row<S: BookingPostStore>(
    store: &S,
    tx: &mut S::Txn,
    row: &OutboxRow,
    sweeper: bool,
) -> BpResult<BookingPostId> {
    let bp = store
        .lock_bp(tx, row.booking_post_id)
        .await?
        .ok_or(BookingPostError::Guard("bp_missing"))?;
    let now = store.clock_timestamp();
    let lease_over = row.claim_until.is_some_and(|c| c < now);
    let current = bp.state == BpState::Sending
        && row.attempt_no == bp.attempt_seq
        && row.state == OutboxState::Claimed
        && (!sweeper || lease_over);
    if !current {
        return Err(BookingPostError::State { cur: bp.state });
    }
    store
        .cas(
            tx,
            bp.id,
            &[BpState::Sending],
            bp.version,
            BpPatch::to(BpState::SendUnknown),
        )
        .await?
        .ok_or(BookingPostError::State { cur: bp.state })?;
    store
        .raise_alert(tx, bp.id, AlertKind::SendUnknown, now)
        .await?;
    let moved = store
        .set_outbox(
            tx,
            row.id,
            &[OutboxState::Claimed],
            OutboxState::Unknown,
            None,
        )
        .await?;
    if !moved {
        return Err(BookingPostError::Guard("bp_no_requeue"));
    }
    store.ledger_head(tx).await?;
    Ok(bp.id)
}

/// Expiry in SQL: `booking_post < booking_alert | outbox < ledger_head`; leases use
/// `clock_timestamp()`.
#[cfg(feature = "postgres")]
pub mod pg {
    use sqlx::{Postgres, Transaction};
    use toolaah_types::OutboxId;

    use super::super::super::{BookingPostError, BookingPostId, BpResult, BpState};
    use super::super::{db, state};
    use super::Unknown;

    /// `/unknown` in `tx`.
    pub async fn unknown(
        tx: &mut Transaction<'_, Postgres>,
        req: Unknown,
    ) -> BpResult<BookingPostId> {
        expire(tx, req.outbox_id, Some(req.attempt_no)).await
    }

    /// One sweeper txn: the oldest expired claim of a current attempt, if any.
    pub async fn sweep_one(tx: &mut Transaction<'_, Postgres>) -> BpResult<Option<BookingPostId>> {
        let row: Option<(i64,)> = sqlx::query_as(
            "SELECT o.id FROM outbox o JOIN booking_post b ON b.id = o.booking_post_id \
             WHERE o.kind = 'booking_post' AND o.state = 'CLAIMED' \
             AND o.claim_until < clock_timestamp() AND b.state = 'SENDING' \
             AND b.attempt_seq = o.attempt_no ORDER BY o.claim_until, o.id LIMIT 1",
        )
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        let Some((id,)) = row else {
            return Ok(None);
        };
        expire(tx, OutboxId::new(id), None).await.map(Some)
    }

    /// One row: recheck under the lock, SEND_UNKNOWN, alert, outbox `UNKNOWN`, `ledger_head`.
    async fn expire(
        tx: &mut Transaction<'_, Postgres>,
        outbox_id: OutboxId,
        attempt_no: Option<u32>,
    ) -> BpResult<BookingPostId> {
        let row: Option<(i64, i32, String, bool)> = sqlx::query_as(
            "SELECT booking_post_id, attempt_no, state, \
             COALESCE(claim_until < clock_timestamp(), false) FROM outbox \
             WHERE id = $1 AND kind = 'booking_post'",
        )
        .bind(outbox_id.get())
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        let Some((bp_id, row_attempt, row_state, lease_over)) = row else {
            return Err(BookingPostError::Guard("bp_outbox_missing"));
        };
        let bp: Option<(String, i32, i32)> = sqlx::query_as(
            "SELECT state, attempt_seq, version FROM booking_post WHERE id = $1 FOR NO KEY UPDATE",
        )
        .bind(bp_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        let Some((cur, seq, version)) = bp else {
            return Err(BookingPostError::Guard("bp_missing"));
        };
        let cur = state(&cur)?;
        let asked = attempt_no.map_or(lease_over, |a| i64::from(a) == i64::from(row_attempt));
        if cur != BpState::Sending || row_attempt != seq || row_state != "CLAIMED" || !asked {
            return Err(BookingPostError::State { cur });
        }
        sqlx::query(
            "UPDATE booking_post SET state = 'SEND_UNKNOWN', version = version + 1 \
             WHERE id = $1 AND version = $2 AND state = 'SENDING'",
        )
        .bind(bp_id)
        .bind(version)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        sqlx::query(
            "INSERT INTO booking_alert (booking_post_id, kind, at) \
             VALUES ($1, 'send_unknown', clock_timestamp()) ON CONFLICT DO NOTHING",
        )
        .bind(bp_id)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        sqlx::query(
            "UPDATE outbox SET state = 'UNKNOWN' WHERE id = $1 AND state = 'CLAIMED' \
             AND ($2 OR claim_until < clock_timestamp())",
        )
        .bind(outbox_id.get())
        .bind(attempt_no.is_some())
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        sqlx::query("SELECT last_seq FROM ledger_head WHERE id = 1 FOR UPDATE")
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        Ok(BookingPostId::new(bp_id))
    }
}
