//! Classify-fail txn (txn §4 L4; R2-4, R2-10; FR-144): read the outbox row unlocked, lock
//! `booking_post`, CAS `SENDING -> HELD_UNPOSTED` + `held` alert (savepoint: an alert failure never
//! blocks the hold), then the outbox row `NEW -> RETIRED`. Not SENDING is 2014, nothing written.
//! A successful handoff of this kind leases the row until `clock_timestamp() + 10 s`; the pull
//! response carries `lease_remaining_ms` from `clock_timestamp()` at response build.

use std::time::Duration;

use toolaah_clock::UtcTime;
use toolaah_types::OutboxId;

use super::super::{
    AlertKind, BookingPostError, BookingPostId, BookingPostStore, BpPatch, BpResult, BpState,
    OutboxState,
};

/// Lease of a handed booking row (R2-4).
pub const LEASE: Duration = Duration::from_secs(10);

const SP: &str = "classify_alert";

/// Classify-fail of outbox row `outbox_id` in `tx`.
pub async fn run<S: BookingPostStore>(
    store: &S,
    tx: &mut S::Txn,
    outbox_id: OutboxId,
) -> BpResult<BookingPostId> {
    let row = store
        .outbox_row(tx, outbox_id)
        .await?
        .ok_or(BookingPostError::Guard("bp_outbox_missing"))?;
    let bp = store
        .lock_bp(tx, row.booking_post_id)
        .await?
        .ok_or(BookingPostError::Guard("bp_missing"))?;
    if bp.state != BpState::Sending || row.state != OutboxState::New {
        return Err(BookingPostError::State { cur: bp.state });
    }
    store
        .cas(
            tx,
            bp.id,
            &[BpState::Sending],
            bp.version,
            BpPatch::to(BpState::HeldUnposted),
        )
        .await?
        .ok_or(BookingPostError::State { cur: bp.state })?;
    store.savepoint(tx, SP).await?;
    let at = store.clock_timestamp();
    if store
        .raise_alert(tx, bp.id, AlertKind::Held, at)
        .await
        .is_ok()
    {
        store.release(tx, SP).await?;
    } else {
        store.rollback_to(tx, SP).await?;
        store.release(tx, SP).await?;
    }
    let retired = store
        .set_outbox(tx, row.id, &[OutboxState::New], OutboxState::Retired, None)
        .await?;
    if !retired {
        return Err(BookingPostError::Guard("bp_no_requeue"));
    }
    store.ledger_head(tx).await?;
    Ok(bp.id)
}

/// After a successful handoff of a booking row: `claim_until = clock_timestamp() + LEASE`.
pub async fn lease<S: BookingPostStore>(
    store: &S,
    tx: &mut S::Txn,
    outbox_id: OutboxId,
) -> BpResult<UtcTime> {
    let until = store
        .clock_timestamp()
        .checked_add(LEASE)
        .ok_or(BookingPostError::Db(toolaah_ports::ErrorCode::Internal))?;
    let set = store
        .set_outbox(
            tx,
            outbox_id,
            &[OutboxState::Claimed],
            OutboxState::Claimed,
            Some(until),
        )
        .await?;
    if !set {
        return Err(BookingPostError::State {
            cur: BpState::Sending,
        });
    }
    Ok(until)
}

/// `claim_until - clock_timestamp()` in ms, at least 0, read when the response is built.
pub fn lease_remaining_ms<S: BookingPostStore>(store: &S, claim_until: UtcTime) -> u64 {
    let left = claim_until
        .unix_micros()
        .saturating_sub(store.clock_timestamp().unix_micros());
    u64::try_from(left / 1000).unwrap_or(0)
}

/// Classify-fail and the lease in SQL: `booking_post < booking_alert | outbox < ledger_head`.
#[cfg(feature = "postgres")]
pub mod pg {
    use sqlx::{Postgres, Transaction};
    use toolaah_clock::UtcTime;
    use toolaah_types::OutboxId;

    use super::super::super::{BookingPostError, BookingPostId, BpResult, BpState};
    use super::super::{db, state};

    /// Classify-fail of outbox row `outbox_id` in `tx`.
    pub async fn run(
        tx: &mut Transaction<'_, Postgres>,
        outbox_id: OutboxId,
    ) -> BpResult<BookingPostId> {
        let row: Option<(i64,)> = sqlx::query_as(
            "SELECT booking_post_id FROM outbox WHERE id = $1 AND kind = 'booking_post'",
        )
        .bind(outbox_id.get())
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        let Some((bp_id,)) = row else {
            return Err(BookingPostError::Guard("bp_outbox_missing"));
        };
        let bp: Option<(String, i32)> = sqlx::query_as(
            "SELECT state, version FROM booking_post WHERE id = $1 FOR NO KEY UPDATE",
        )
        .bind(bp_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        let Some((cur, version)) = bp else {
            return Err(BookingPostError::Guard("bp_missing"));
        };
        let cur = state(&cur)?;
        if cur != BpState::Sending {
            return Err(BookingPostError::State { cur });
        }
        sqlx::query(
            "UPDATE booking_post SET state = 'HELD_UNPOSTED', version = version + 1 \
             WHERE id = $1 AND version = $2 AND state = 'SENDING'",
        )
        .bind(bp_id)
        .bind(version)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        sqlx::query("SAVEPOINT classify_alert")
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        let alert = sqlx::query(
            "INSERT INTO booking_alert (booking_post_id, kind, at) \
             VALUES ($1, 'held', clock_timestamp()) ON CONFLICT DO NOTHING",
        )
        .bind(bp_id)
        .execute(&mut **tx)
        .await;
        match alert {
            Ok(_) => {
                sqlx::query("RELEASE SAVEPOINT classify_alert")
                    .execute(&mut **tx)
                    .await
                    .map_err(db)?;
            }
            Err(_) => {
                sqlx::query("ROLLBACK TO SAVEPOINT classify_alert")
                    .execute(&mut **tx)
                    .await
                    .map_err(db)?;
            }
        }
        let retired =
            sqlx::query("UPDATE outbox SET state = 'RETIRED' WHERE id = $1 AND state = 'NEW'")
                .bind(outbox_id.get())
                .execute(&mut **tx)
                .await
                .map_err(db)?;
        if retired.rows_affected() != 1 {
            return Err(BookingPostError::State { cur });
        }
        sqlx::query("SELECT last_seq FROM ledger_head WHERE id = 1 FOR UPDATE")
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        Ok(BookingPostId::new(bp_id))
    }

    /// The 10 s lease of a handed booking row; returns `claim_until`.
    pub async fn lease(
        tx: &mut Transaction<'_, Postgres>,
        outbox_id: OutboxId,
    ) -> BpResult<UtcTime> {
        let until: Option<(i64,)> = sqlx::query_as(
            "UPDATE outbox SET claim_until = clock_timestamp() + interval '10 seconds' \
             WHERE id = $1 AND kind = 'booking_post' AND state = 'CLAIMED' \
             RETURNING (extract(epoch FROM claim_until) * 1000000)::bigint",
        )
        .bind(outbox_id.get())
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        let Some((micros,)) = until else {
            return Err(BookingPostError::State {
                cur: BpState::Sending,
            });
        };
        Ok(UtcTime::from_unix_micros(micros))
    }

    /// `lease_remaining_ms` from `clock_timestamp()` at response build.
    pub async fn lease_remaining_ms(
        tx: &mut Transaction<'_, Postgres>,
        outbox_id: OutboxId,
    ) -> BpResult<i64> {
        let (ms,): (i64,) = sqlx::query_as(
            "SELECT GREATEST(0, extract(epoch FROM (claim_until - clock_timestamp())) * 1000)::bigint \
             FROM outbox WHERE id = $1",
        )
        .bind(outbox_id.get())
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
        Ok(ms)
    }
}
