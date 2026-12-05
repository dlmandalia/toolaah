//! Clerk txns (txn §5; FR-147..FR-149; -api.md §2). Mark-sent is the ack/post txn as a human-ack
//! (`ack_kind = 'clerk'`, session user, `Clock::now_utc`, `seen_in_group = true`) from SEND_UNKNOWN,
//! ACKED or HELD_UNPOSTED, with the same F6 + `dup_key` revalidation; not seen is 2016. Resend from
//! SEND_UNKNOWN or HELD_UNPOSTED goes back to SENDING with a new outbox row; drop goes to DROPPED and
//! retires live outbox rows and alerts. SENDING/ACKED resend and ACKED drop are 2014; anything after
//! POSTED/DROPPED is an NFR-17 no-op.

use toolaah_clock::Clock;
use toolaah_types::{OutboxId, Version};

use super::super::{
    AckInfo, AckKind, BookingPost, BookingPostError, BookingPostId, BookingPostStore, BpPatch,
    BpResult, BpState, NewOutbox,
};
use super::ack_post::{self, AckOutcome};

/// `POST /v1/booking-posts/{id}/mark-sent`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkSent {
    pub id: BookingPostId,
    pub expected_version: Version,
    /// Session user.
    pub user: String,
    pub seen_in_group: bool,
}

/// What a resend or drop did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClerkOutcome {
    /// SENDING again with a new outbox row.
    Resent {
        id: BookingPostId,
        outbox_id: OutboxId,
    },
    /// DROPPED.
    Dropped { id: BookingPostId },
    /// Already POSTED/DROPPED: nothing written (NFR-17).
    NoOp { id: BookingPostId, state: BpState },
}

const MARKABLE: [BpState; 3] = [BpState::SendUnknown, BpState::Acked, BpState::HeldUnposted];
const PARKED: [BpState; 2] = [BpState::SendUnknown, BpState::HeldUnposted];

async fn locked<S: BookingPostStore>(
    store: &S,
    tx: &mut S::Txn,
    id: BookingPostId,
) -> BpResult<BookingPost> {
    store
        .lock_bp(tx, id)
        .await?
        .ok_or(BookingPostError::Guard("bp_missing"))
}

fn check(bp: &BookingPost, allowed: &[BpState], expected: Version) -> BpResult<()> {
    if !allowed.contains(&bp.state) {
        return Err(BookingPostError::State { cur: bp.state });
    }
    if bp.version != expected {
        return Err(BookingPostError::Version);
    }
    Ok(())
}

/// Mark-sent (human-ack) in `tx`.
pub async fn mark_sent<S: BookingPostStore>(
    store: &S,
    tx: &mut S::Txn,
    clock: &dyn Clock,
    req: MarkSent,
) -> BpResult<AckOutcome> {
    if !req.seen_in_group {
        return Err(BookingPostError::SeenRequired);
    }
    let bp = locked(store, tx, req.id).await?;
    if bp.state.is_final() {
        return ack_post::replay(store, tx, &bp).await;
    }
    check(&bp, &MARKABLE, req.expected_version)?;
    let info = AckInfo {
        kind: AckKind::Clerk,
        outbox_id: None,
        acked_by: Some(req.user),
        at: clock.now_utc(),
        seen_in_group: Some(true),
    };
    ack_post::post_locked(store, tx, bp, Some(info), None).await
}

/// Resend in `tx`: `auto_attempts = 0`, `manual_resends + 1`, `attempt_seq + 1`, new row.
pub async fn resend<S: BookingPostStore>(
    store: &S,
    tx: &mut S::Txn,
    id: BookingPostId,
    expected_version: Version,
) -> BpResult<ClerkOutcome> {
    let bp = locked(store, tx, id).await?;
    if bp.state.is_final() {
        return Ok(ClerkOutcome::NoOp {
            id,
            state: bp.state,
        });
    }
    check(&bp, &PARKED, expected_version)?;
    let mut patch = BpPatch::to(BpState::Sending);
    patch.auto_attempts = Some(0);
    patch.manual_resends = Some(bp.manual_resends + 1);
    patch.attempt_seq = Some(bp.attempt_seq + 1);
    let next = store
        .cas(tx, id, &PARKED, bp.version, patch)
        .await?
        .ok_or(BookingPostError::State { cur: bp.state })?;
    store.retire_live(tx, &bp.idem_key, None).await?;
    let not_before = store.clock_timestamp();
    let outbox_id = store
        .insert_outbox(
            tx,
            NewOutbox {
                booking_post_id: id,
                attempt_no: next.attempt_seq,
                idem_key: bp.idem_key,
                not_before,
            },
        )
        .await?;
    store.ledger_head(tx).await?;
    Ok(ClerkOutcome::Resent { id, outbox_id })
}

/// Drop in `tx`: DROPPED, live outbox rows RETIRED, alerts retired.
pub async fn drop<S: BookingPostStore>(
    store: &S,
    tx: &mut S::Txn,
    id: BookingPostId,
    expected_version: Version,
) -> BpResult<ClerkOutcome> {
    let bp = locked(store, tx, id).await?;
    if bp.state.is_final() {
        return Ok(ClerkOutcome::NoOp {
            id,
            state: bp.state,
        });
    }
    check(&bp, &PARKED, expected_version)?;
    store
        .cas(tx, id, &PARKED, bp.version, BpPatch::to(BpState::Dropped))
        .await?
        .ok_or(BookingPostError::State { cur: bp.state })?;
    store.retire_alerts(tx, id, store.clock_timestamp()).await?;
    store.retire_live(tx, &bp.idem_key, None).await?;
    store.ledger_head(tx).await?;
    Ok(ClerkOutcome::Dropped { id })
}

/// The clerk txns in SQL. Mark-sent is ack/post's locked half; resend is `booking_post < outbox <
/// ledger_head`; drop is `booking_post < booking_alert | outbox < ledger_head`.
#[cfg(feature = "postgres")]
pub mod pg {
    use sqlx::{Postgres, Transaction};
    use toolaah_types::OutboxId;

    use super::super::super::{AckInfo, AckKind, BookingPostError, BookingPostId, BpResult};
    use super::super::ack_post::{self, AckOutcome};
    use super::super::db;
    use super::{ClerkOutcome, MARKABLE, MarkSent, PARKED};

    /// Mark-sent in `tx`; `at` is `Clock::now_utc`.
    pub async fn mark_sent(
        tx: &mut Transaction<'_, Postgres>,
        req: &MarkSent,
        at: toolaah_clock::UtcTime,
    ) -> BpResult<AckOutcome> {
        if !req.seen_in_group {
            return Err(BookingPostError::SeenRequired);
        }
        let bp = ack_post::pg::lock(tx, req.id).await?;
        if bp.state.is_final() {
            return ack_post::pg::replay(tx, &bp).await;
        }
        if !MARKABLE.contains(&bp.state) {
            return Err(BookingPostError::State { cur: bp.state });
        }
        if bp.version != req.expected_version.get() {
            return Err(BookingPostError::Version);
        }
        let info = AckInfo {
            kind: AckKind::Clerk,
            outbox_id: None,
            acked_by: Some(req.user.clone()),
            at,
            seen_in_group: Some(true),
        };
        ack_post::pg::post_locked(tx, &bp, Some(info), None).await
    }

    /// Resend in `tx`.
    pub async fn resend(
        tx: &mut Transaction<'_, Postgres>,
        id: BookingPostId,
        expected_version: i32,
    ) -> BpResult<ClerkOutcome> {
        let bp = ack_post::pg::lock(tx, id).await?;
        if bp.state.is_final() {
            return Ok(ClerkOutcome::NoOp {
                id,
                state: bp.state,
            });
        }
        if !PARKED.contains(&bp.state) {
            return Err(BookingPostError::State { cur: bp.state });
        }
        if bp.version != expected_version {
            return Err(BookingPostError::Version);
        }
        sqlx::query(
            "UPDATE booking_post SET state = 'SENDING', auto_attempts = 0, \
             manual_resends = manual_resends + 1, attempt_seq = attempt_seq + 1, \
             version = version + 1 WHERE id = $1 AND version = $2 \
             AND state IN ('SEND_UNKNOWN', 'HELD_UNPOSTED')",
        )
        .bind(id.get())
        .bind(expected_version)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        sqlx::query(
            "UPDATE outbox SET state = 'RETIRED', claim_until = NULL WHERE idem_key = $1 \
             AND kind = 'booking_post' AND state IN ('NEW', 'CLAIMED')",
        )
        .bind(&bp.idem_key)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        let (outbox_id,): (i64,) = sqlx::query_as(
            "INSERT INTO outbox (kind, payload, booking_post_id, attempt_no, idem_key, state, \
             due_at) SELECT 'booking_post', b.payload, b.id, b.attempt_seq, b.idem_key, 'NEW', \
             clock_timestamp() FROM booking_post b WHERE b.id = $1 RETURNING id",
        )
        .bind(id.get())
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
        sqlx::query("SELECT last_seq FROM ledger_head WHERE id = 1 FOR UPDATE")
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        Ok(ClerkOutcome::Resent {
            id,
            outbox_id: OutboxId::new(outbox_id),
        })
    }

    /// Drop in `tx`.
    pub async fn drop(
        tx: &mut Transaction<'_, Postgres>,
        id: BookingPostId,
        expected_version: i32,
    ) -> BpResult<ClerkOutcome> {
        let bp = ack_post::pg::lock(tx, id).await?;
        if bp.state.is_final() {
            return Ok(ClerkOutcome::NoOp {
                id,
                state: bp.state,
            });
        }
        if !PARKED.contains(&bp.state) {
            return Err(BookingPostError::State { cur: bp.state });
        }
        if bp.version != expected_version {
            return Err(BookingPostError::Version);
        }
        sqlx::query(
            "UPDATE booking_post SET state = 'DROPPED', version = version + 1 \
             WHERE id = $1 AND version = $2 AND state IN ('SEND_UNKNOWN', 'HELD_UNPOSTED')",
        )
        .bind(id.get())
        .bind(expected_version)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        sqlx::query(
            "UPDATE booking_alert SET retired_at = clock_timestamp() \
             WHERE booking_post_id = $1 AND retired_at IS NULL",
        )
        .bind(id.get())
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        sqlx::query(
            "UPDATE outbox SET state = 'RETIRED', claim_until = NULL WHERE idem_key = $1 \
             AND kind = 'booking_post' AND state IN ('NEW', 'CLAIMED')",
        )
        .bind(&bp.idem_key)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        sqlx::query("SELECT last_seq FROM ledger_head WHERE id = 1 FOR UPDATE")
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        Ok(ClerkOutcome::Dropped { id })
    }
}
